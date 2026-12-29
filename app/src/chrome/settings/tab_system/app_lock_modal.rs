use super::*;

pub(super) fn open_app_lock_dialog(
    view: &mut SettingsWindowView,
    mode: AppLockDialogMode,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) {
    let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    UiInputRegistry::remove_prefix(input_owner, "settings.applock.", &mut *cx);
    view.state.app_lock_dialog_mode = Some(mode);
    view.state.app_lock_dialog_error = None;
    let (first_key, placeholder) = match mode {
        AppLockDialogMode::Setup => ("settings.applock.new", "settings.appLock.newPasswordPlaceholder"),
        AppLockDialogMode::Change => ("settings.applock.current", "settings.appLock.currentPasswordForChangePlaceholder"),
        AppLockDialogMode::Disable => ("settings.applock.current", "settings.appLock.currentPasswordForDisablePlaceholder"),
    };
    let _ = UiInputRegistry::ensure_masked(first_key, "", messages.text(placeholder), window, &mut *cx);
    UiInputRegistry::focus(first_key, window, &mut *cx);
    cx.notify();
}

/// Real `AppLock` "Set / Change / Disable Master Password" `NcDialog` overlay.
pub(in crate::chrome::settings) fn render_app_lock_modal(
    view: &SettingsWindowView,
    window: &mut Window,
    cx: &mut Context<SettingsWindowView>,
) -> Option<AnyElement> {
    let input_owner = window.window_handle().window_id();
    let messages = crate::chrome::i18n::Messages::current(cx);
    let mode = view.state.app_lock_dialog_mode?;
    let saving=view.state.app_lock_saving;
    let tokens = view.tokens(cx).security_surface();
    let ui = to_ui_tokens(&tokens);

    let current_state = UiInputRegistry::ensure_masked(
        "settings.applock.current",
        "",
        messages.text(if matches!(mode, AppLockDialogMode::Disable) {
            "settings.appLock.currentPasswordForDisablePlaceholder"
        } else {
            "settings.appLock.currentPasswordForChangePlaceholder"
        }),
        window,
        &mut *cx,
    );
    let new_state = UiInputRegistry::ensure_masked(
        "settings.applock.new",
        "",
        messages.text("settings.appLock.newPasswordPlaceholder"),
        window,
        &mut *cx,
    );
    let confirm_state = UiInputRegistry::ensure_masked(
        "settings.applock.confirm",
        "",
        messages.text("settings.appLock.confirmPasswordPlaceholder"),
        window,
        &mut *cx,
    );

    let (title, description, submit_label, submit_variant) = match mode {
        AppLockDialogMode::Setup => (
            "settings.appLock.setupPasswordTitle",
            "settings.appLock.setupPasswordDescription",
            "settings.appLock.savePassword",
            NcButtonVariant::Default,
        ),
        AppLockDialogMode::Change => (
            "settings.appLock.changePasswordTitle",
            "settings.appLock.changePasswordDescription",
            "settings.appLock.replacePassword",
            NcButtonVariant::Default,
        ),
        AppLockDialogMode::Disable => (
            "settings.appLock.disableTitle",
            "settings.appLock.disableDescription",
            "settings.appLock.disable",
            NcButtonVariant::Destructive,
        ),
    };

    let mut dialog = NcDialog::new("settings-applock-dialog", messages.text(title), &ui)
        .description(messages.text(description))
        .width(440.0)
        .hide_close_button(saving).dismiss_on_escape(!saving).dismiss_on_backdrop(!saving)
        .on_close(cx.listener(move |this, _, _, cx| {
            this.state.app_lock_dialog_mode = None;
            this.state.app_lock_dialog_error = None;
            UiInputRegistry::remove_prefix(input_owner, "settings.applock.", &mut *cx);
            cx.notify();
        }));

    if matches!(mode, AppLockDialogMode::Change | AppLockDialogMode::Disable) {
        dialog = dialog.child(
            NcField::new(messages.text("settings.appLock.currentPassword"), &ui)
                .required(true)
                .control(
                    NcInput::new(&current_state, &ui)
                        .size(NcInputSize::Sm)
                        .mask_toggle(true),
                ),
        );
    }

    if matches!(mode, AppLockDialogMode::Setup | AppLockDialogMode::Change) {
        dialog = dialog
            .child(
                NcField::new(messages.text("settings.appLock.newPassword"), &ui)
                    .required(true)
                    .control(
                        NcInput::new(&new_state, &ui)
                            .size(NcInputSize::Sm)
                            .mask_toggle(true),
                    ),
            )
            .child(
                NcField::new(messages.text("settings.appLock.confirmPassword"), &ui)
                    .required(true)
                    .control(
                        NcInput::new(&confirm_state, &ui)
                            .size(NcInputSize::Sm)
                            .mask_toggle(true),
                    ),
            );
    }

    if let Some(ref err) = view.state.app_lock_dialog_error {
        dialog = dialog.child(
            div()
                .w_full()
                .px(px(10.0))
                .py(px(8.0))
                .rounded(px(RADIUS_MD))
                .border_1()
                .border_color(tokens.destructive.alpha(0.35))
                .bg(tokens.destructive.alpha(0.10))
                .text_size(px(12.0))
                .text_color(tokens.destructive)
                .child(err.clone()),
        );
    }

    dialog = dialog.footer(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .child(
                NcButton::new("applock-dialog-cancel", &ui).disabled(saving)
                    .variant(NcButtonVariant::Outline)
                    .size(NcButtonSize::Sm)
                    .label(messages.text("common.cancel"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.state.app_lock_dialog_mode = None;
                        this.state.app_lock_dialog_error = None;
                        UiInputRegistry::remove_prefix(input_owner, "settings.applock.", &mut *cx);
                        cx.notify();
                    })),
            )
            .child(
                NcButton::new("applock-dialog-submit", &ui).disabled(saving)
                    .variant(submit_variant)
                    .size(NcButtonSize::Sm)
                    .label(messages.text(match (saving, mode) {
                        (true, AppLockDialogMode::Disable) => "settings.appLock.disabling",
                        (true, _) => "settings.appLock.savingPassword",
                        _ => submit_label,
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let current = UiInputRegistry::value(input_owner, "settings.applock.current", &*cx);
                        let next_pw = UiInputRegistry::value(input_owner, "settings.applock.new", &*cx);
                        let confirm_pw = UiInputRegistry::value(input_owner, "settings.applock.confirm", &*cx);

                        let validation = validate_app_lock_change_typed(
                            mode,
                            |_|true, // The saved verifier is checked during the atomic update below.
                            &current,
                            &next_pw,
                            &confirm_pw,
                        );
                        if let Err(err) = validation {
                            this.state.app_lock_dialog_error =
                                Some(messages.text(map_app_lock_change_error(err)).to_string());
                            cx.notify();
                            return;
                        }

                        let Some(profile)=this.settings_runtime.as_ref().map(|s|s.root_dir().to_owned()) else {
                            this.state.app_lock_dialog_error=Some(messages.text("toast.settingsUnavailable").into());cx.notify();return;
                        };
                        if this.state.app_lock_saving {return;}
                        this.state.app_lock_saving=true;
                        this.state.app_lock_dialog_error=None;
                        let job=crate::tokio_bridge::TokioRuntime::handle(cx).spawn_blocking(move||{
                            let mut sr=crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(profile.clone())?;
                            match mode {
                                AppLockDialogMode::Setup => sr.set_app_lock_password(&next_pw)?,
                                AppLockDialogMode::Change => sr.change_app_lock_password(&current,&next_pw)?,
                                AppLockDialogMode::Disable => sr.clear_app_lock(&current)?,
                            }
                            Ok::<_,netcatty_domain::DomainError>((profile,sr.is_app_lock_configured()))
                        });
                        let task=cx.spawn(async move|view,cx|{
                            let result=job.await;
                            let _=view.update(cx,|view,cx|{
                                view.state.app_lock_saving=false;
                                match result {
                                    Ok(Ok((profile,enabled)))=>{
                                        if let Some(sr)=view.settings_runtime.as_mut(){ let _=sr.refresh_lock_settings(); }
                                        view.state.app_lock_enabled=enabled;
                                        if !enabled {
                                            view.state.system_unlock_enabled = false;
                                            view.state.system_unlock_auto_prompt_enabled = false;
                                        }
                                        view.state.app_lock_dialog_mode=None;
                                        view.state.app_lock_dialog_error=None;
                                        UiInputRegistry::remove_prefix(input_owner, "settings.applock.", &mut *cx);
                                        cx.set_global(crate::runtime::settings_runtime::LockSettingsChanged(profile));
                                    }
                                    Ok(Err(netcatty_domain::DomainError::Validation(reason))) if reason == "Current master password is incorrect." => {
                                        view.state.app_lock_dialog_error = Some(messages.text("settings.appLock.validation.incorrect").into());
                                    }
                                    Ok(Err(e))=>{view.state.app_lock_dialog_error=Some(e.to_string());}
                                    Err(e)=>{view.state.app_lock_dialog_error=Some(e.to_string());}
                                }
                                cx.notify();
                            });
                        });
                        this.bg_tasks.push(task);
                        cx.notify();
                    })),
            ),
    );

    Some(dialog.into_any_element())
}

impl SettingsWindowView {
    pub(crate) fn crash_logs_dir(&self) -> PathBuf {
        self.settings_runtime
            .as_ref()
            .map(|rt| rt.root_dir().join("crash-logs"))
            .unwrap_or_else(crate::runtime::crash_logs::default_crash_logs_dir)
    }

    pub(in crate::chrome::settings) fn list_crash_logs(dir: PathBuf) -> Vec<CrashLogFileSummary> {
        let mut logs = Vec::new();
        if let Ok(read_dir) = std::fs::read_dir(&dir) {
            for entry in read_dir.flatten() {
                let path = entry.path();
                if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                    continue;
                }
                let Some(file_name) = path.file_name().and_then(|n| n.to_str()).map(str::to_owned)
                else {
                    continue;
                };
                if !crate::runtime::crash_logs::validate_crash_log_filename(&file_name) {
                    continue;
                }
                let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
                let content = std::fs::read_to_string(&path).unwrap_or_default();
                let entry_count = content.lines().filter(|l| !l.trim().is_empty()).count();
                let date = file_name
                    .trim_start_matches("crash-")
                    .trim_end_matches(".jsonl")
                    .trim_end_matches(".log")
                    .to_string();
                logs.push(CrashLogFileSummary {
                    file_name,
                    date,
                    entry_count,
                    size,
                });
            }
        }
        logs.sort_by(|a, b| b.file_name.cmp(&a.file_name));
        logs
    }

    pub(crate) fn refresh_crash_logs(&mut self) {
        self.state.crash_logs = Self::list_crash_logs(self.crash_logs_dir());
        if let Some(ref expanded) = self.state.expanded_crash_log {
            if !self
                .state
                .crash_logs
                .iter()
                .any(|l| &l.file_name == expanded)
            {
                self.state.expanded_crash_log = None;
                self.state.expanded_crash_entries.clear();
            }
        }
        self.state.crash_log_notice = None;
    }

    pub(crate) fn toggle_crash_log(&mut self, file_name: &str) {
        if !crate::runtime::crash_logs::validate_crash_log_filename(file_name) {
            return;
        }
        if self.state.expanded_crash_log.as_deref() == Some(file_name) {
            self.state.expanded_crash_log = None;
            self.state.expanded_crash_entries.clear();
            return;
        }
        let path = self.crash_logs_dir().join(file_name);
        if !path.symlink_metadata().is_ok_and(|meta| meta.is_file()) {
            return;
        }
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        let mut entries = Vec::new();
        for line in content.lines().filter(|l| !l.trim().is_empty()) {
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(line) {
                entries.push(CrashLogEntry {
                    timestamp: v
                        .get("timestamp")
                        .and_then(|t| t.as_str())
                        .unwrap_or_default()
                        .to_string(),
                    source: v
                        .get("source")
                        .and_then(|s| s.as_str())
                        .unwrap_or("app")
                        .to_string(),
                    message: v
                        .get("message")
                        .and_then(|m| m.as_str())
                        .unwrap_or(line)
                        .to_string(),
                    stack: v
                        .get("stack")
                        .and_then(|s| s.as_str())
                        .map(str::to_owned),
                });
            } else {
                entries.push(CrashLogEntry {
                    timestamp: String::new(),
                    source: "log".into(),
                    message: line.to_string(),
                    stack: None,
                });
            }
        }
        self.state.expanded_crash_log = Some(file_name.to_string());
        self.state.expanded_crash_entries = entries;
    }

    pub(crate) fn clear_crash_logs(&mut self, cx: &App) {
        let dir = self.crash_logs_dir();
        let removed = crate::runtime::crash_logs::clear_crash_logs_in_dir(&dir);
        self.refresh_crash_logs();
        self.state.expanded_crash_log = None;
        self.state.expanded_crash_entries.clear();
        self.state.crash_log_notice = Some(crate::chrome::i18n::Messages::current(cx)
            .format("settings.system.crashLogs.cleared", &[("count", &removed.to_string())]));
    }
}
