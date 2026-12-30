//! Session-log toolbar actions and platform file selection.
use super::*;
use gpui_kit::{PromptButton, PromptLevel};
use netcatty_domain::session_log::{
    default_filename,
    live::{LogOptions, LogTarget},
    needs_overwrite_prompt,
};
use netcatty_terminal::chrome::SessionLogAction;
use std::{
    io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use crate::runtime::settings_runtime::session_logs::LogApplication;

impl NetcattyShell {
    pub(super) fn session_log_action(
        &mut self,
        id: &str,
        action: SessionLogAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((generation, recording)) =
            self.workspace_controller.sessions.session_log_attempt(id)
        else {
            return;
        };
        let id = id.to_owned();
        if action == SessionLogAction::Toggle && recording.status().manual_active {
            cx.spawn(async move |_, cx| {
                if let Err(error) = recording.stop().await {
                    cx.update(|_| toast_error(error.to_string(), None));
                }
            })
            .detach();
            return;
        }
        if action == SessionLogAction::Toggle {
            if recording.is_retired() || self.session_log_choosers.get(&id) == Some(&generation) {
                return;
            }
            let Some(session) = self.workspace_controller.sessions.get_session(&id) else {
                return;
            };
            let session = session.read(cx);
            if session.display_status() != netcatty_terminal::SessionStatus::Connected {
                return;
            }
            let host = if session.label.is_empty() {
                session.address.clone()
            } else {
                session.label.clone()
            };
            let prefs = self
                .settings_runtime
                .as_ref()
                .map(|runtime| runtime.session_log_preferences())
                .unwrap_or_default();
            let time = chrono::Utc::now().timestamp_millis();
            let mut proposed = PathBuf::from(default_filename(&host, &id, time));
            proposed.set_extension(prefs.format.extension());
            let directory = prefs.directory.or_else(dirs::home_dir).unwrap_or_default();
            let picker = cx.prompt_for_new_path(&directory, proposed.to_str());
            self.session_log_choosers.insert(id.clone(), generation);
            cx.spawn_in(window, async move |shell, cx| {
                let operation: Result<(), String> = async {
                    let Some(chosen) = picker
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?
                    else {
                        return Ok(());
                    };
                    let target = prefs.format.selected_path(chosen.clone());
                    let exists = cx
                        .background_executor()
                        .spawn({
                            let target = target.clone();
                            async move { target.try_exists() }
                        })
                        .await
                        .map_err(|e| e.to_string())?;
                    if needs_overwrite_prompt(&chosen, &target, exists) {
                        let detail = format!(
                            "{} already exists.",
                            target.file_name().unwrap_or_default().to_string_lossy()
                        );
                        let answer = shell
                            .update_in(cx, |state, window, cx| {
                                state
                                    .session_log_chooser_is_current(&id, generation)
                                    .then(|| {
                                        window.prompt(
                                            PromptLevel::Warning,
                                            "Overwrite session log?",
                                            Some(&detail),
                                            &[
                                                PromptButton::cancel("Cancel"),
                                                PromptButton::ok("Overwrite"),
                                            ],
                                            cx,
                                        )
                                    })
                            })
                            .map_err(|e| e.to_string())?;
                        let Some(answer) = answer else {
                            return Ok(());
                        };
                        if !matches!(answer.await, Ok(1)) {
                            return Ok(());
                        }
                    }
                    let seed = shell
                        .update(cx, |state, cx| {
                            if !state.session_log_chooser_is_current(&id, generation)
                                || recording.is_retired()
                            {
                                return None;
                            }
                            let session = state.workspace_controller.sessions.get_session(&id)?;
                            let session = session.read(cx);
                            (session.display_status()
                                == netcatty_terminal::SessionStatus::Connected)
                                .then(|| session.engine.session_log_seed())
                        })
                        .map_err(|e| e.to_string())?;
                    let Some((initial_line, alternate_screen)) = seed else {
                        return Ok(());
                    };
                    let options = LogOptions {
                        format: prefs.format,
                        host_label: host,
                        start_ms: chrono::Utc::now().timestamp_millis(),
                        timestamps: prefs.timestamps,
                        initial_line,
                        alternate_screen,
                    };
                    recording
                        .start(
                            LogTarget::Selected {
                                path: target,
                                overwrite_confirmed: exists,
                            },
                            options,
                        )
                        .await
                        .map_err(|e| e.to_string())?;
                    Ok(())
                }
                .await;
                let _ = shell.update(cx, |state, _| {
                    if state.session_log_choosers.get(&id) == Some(&generation) {
                        state.session_log_choosers.remove(&id);
                    }
                    if let Err(error) = operation {
                        toast_error(error, None);
                    }
                });
            })
            .detach();
            return;
        }

        let preferred = self
            .settings_runtime
            .as_ref()
            .and_then(SettingsRuntime::log_application);
        cx.spawn(async move |shell, cx| {
            let operation: Result<(), String> = async {
                let path = recording
                    .prepare()
                    .await
                    .map_err(|e| e.to_string())?
                    .ok_or_else(|| "No saved log is available for this session".to_string())?;
                let target_is_current = |state: &NetcattyShell| {
                    state.workspace_controller.sessions.session_generation(&id) == Some(generation)
                };
                if !shell
                    .read_with(cx, |state, _| target_is_current(state))
                    .unwrap_or(false)
                {
                    return Ok(());
                }
                if action == SessionLogAction::Reveal {
                    cx.update(|cx| cx.reveal_path(&path));
                    return Ok(());
                }
                let (path, application) = if action == SessionLogAction::ChooseApplication {
                    let picker = cx.update(|cx| {
                        cx.prompt_for_paths(PathPromptOptions {
                            files: true,
                            directories: cfg!(target_os = "macos"),
                            multiple: false,
                            prompt: Some("Select Application".into()),
                        })
                    });
                    let Some(application) = picker
                        .await
                        .map_err(|e| e.to_string())?
                        .map_err(|e| e.to_string())?
                        .and_then(|paths| paths.into_iter().next())
                    else {
                        return Ok(());
                    };
                    let Some(path) = recording.prepare().await.map_err(|e| e.to_string())? else {
                        return Ok(());
                    };
                    (
                        path,
                        Some(LogApplication {
                            name: application
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned(),
                            path: application,
                        }),
                    )
                } else if action == SessionLogAction::SystemDefault {
                    (path, None)
                } else {
                    (path, preferred)
                };
                if !shell
                    .read_with(cx, |state, _| target_is_current(state))
                    .unwrap_or(false)
                {
                    return Ok(());
                }
                let preference = application.clone();
                cx.background_executor()
                    .spawn(async move {
                        launch_log_file(&path, application.as_ref().map(|app| app.path.as_path()))
                    })
                    .await
                    .map_err(|e| e.to_string())?;
                if matches!(
                    action,
                    SessionLogAction::ChooseApplication | SessionLogAction::SystemDefault
                ) {
                    let saved = shell
                        .update(cx, |state, _| {
                            state
                                .settings_runtime
                                .as_mut()
                                .map(|settings| settings.set_log_application(preference.as_ref()))
                                .transpose()
                        })
                        .map_err(|e| e.to_string())?;
                    saved.map_err(|e| e.to_string())?;
                }
                Ok(())
            }
            .await;
            if operation.is_err() {
                cx.update(|cx| {
                    let messages = crate::chrome::i18n::Messages::current(cx);
                    toast_error(messages.text("terminal.toolbar.openSessionLogFailed").to_owned(), None);
                });
            }
        })
        .detach();
    }

    fn session_log_chooser_is_current(&self, id: &str, generation: u64) -> bool {
        self.session_log_choosers.get(id) == Some(&generation)
            && self.workspace_controller.sessions.session_generation(id) == Some(generation)
    }
}

#[cfg(all(unix, test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn manual_log_extension_collision_requires_overwrite_confirmation() {
    use crate::shell::ui_test_support::{click, wait, window};
    use gpui_kit::test::TestWindowExt;
    use std::fs;

    let root = tempfile::tempdir().unwrap();
    let chosen = root.path().join("capture");
    let target = chosen.with_extension("txt");
    fs::write(&target, b"ORIGINAL_LOG").unwrap();
    let mut settings = SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    settings.update_settings(|s| s.ui_language = "en".into()).unwrap();
    settings.update_local_ui::<serde_json::Value>("netcatty_terminal_toolbar_layout_v1", |raw| {
        *raw = serde_json::json!({
            "order": ["sessionLog"],
            "placement": { "sessionLog": "collapse" }
        });
    }).unwrap();
    let (app, shell, mut ui) = window(root.path());
    let (id, terminal, recording) = ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            s.start_local_tab(None, cx);
            let c = &s.workspace_controller;
            let id = c.focused_session_id(&s.active_tab_id, cx).unwrap();
            let terminal = c.sessions.get_session(&id).unwrap();
            let (_, recording) = c.sessions.session_log_attempt(&id).unwrap();
            (id, terminal, recording)
        })
    });
    wait(&mut ui, "local shell", |ui| {
        ui.read(|cx| {
            terminal.read(cx).display_status() == netcatty_terminal::SessionStatus::Connected
        })
    });
    let toggle = |ui: &mut VisualTestContext| {
        let action = if recording.status().manual_active {
            "terminal-context-Stop session log"
        } else {
            "terminal-context-Start session log"
        };
        ui.update(|w, cx| w.render_frame(cx));
        assert!(ui.debug_bounds("terminal-toolbar-SessionLog").is_none());
        click(ui, "terminal-toolbar-overflow");
        assert!(ui.debug_bounds("terminal-overflow-menu").is_some(), "{action}");
        click(ui, action);
        assert!(ui.debug_bounds("terminal-overflow-menu").is_none());
    };
    for answer in ["Cancel", "Overwrite"] {
        toggle(&mut ui);
        app.simulate_new_path_selection(|_| Some(chosen.clone()));
        wait(&mut ui, "extension collision", |_| app.has_pending_prompt());
        assert_eq!(fs::read(&target).unwrap(), b"ORIGINAL_LOG");
        app.simulate_prompt_answer(answer);
        wait(&mut ui, "chooser settled", |ui| {
            ui.read(|cx| !shell.read(cx).session_log_choosers.contains_key(&id))
        });
        assert_eq!(recording.status().manual_active, answer == "Overwrite");
        if answer == "Cancel" {
            assert_eq!(fs::read(&target).unwrap(), b"ORIGINAL_LOG");
        }
    }
    ui.read(|cx| {
        terminal
            .read(cx)
            .sink
            .send_bytes(bytes::Bytes::from_static(b"printf 'CAPTURE_%s\\n' OK\r"))
    });
    wait(&mut ui, "recorded output", |ui| {
        ui.read(|cx| {
            terminal
                .read(cx)
                .screen_snapshot_text(100)
                .contains("CAPTURE_OK")
        })
    });
    toggle(&mut ui);
    wait(&mut ui, "recording stopped", |_| {
        !recording.status().manual_active
    });
    let saved = fs::read_to_string(target).unwrap();
    assert!(saved.lines().any(|line| line == "CAPTURE_OK"));
    assert!(!saved.contains("ORIGINAL_LOG"));
    assert!(!chosen.exists());
    app.quit();
}

fn launch_log_file(path: &Path, application: Option<&Path>) -> io::Result<()> {
    let (mut command, wait) = if let Some(application) = application {
        if cfg!(target_os = "macos") {
            let mut command = Command::new("/usr/bin/open");
            command.arg("-a").arg(application);
            (command, true)
        } else {
            (Command::new(application), false)
        }
    } else if cfg!(target_os = "macos") {
        (Command::new("/usr/bin/open"), true)
    } else if cfg!(target_os = "windows") {
        (Command::new("explorer.exe"), false)
    } else {
        (Command::new("xdg-open"), true)
    };
    let mut child = command
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if wait {
        let status = child.wait()?;
        if !status.success() {
            return Err(io::Error::other(format!(
                "The file opener returned {status}."
            )));
        }
    } else {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
    Ok(())
}

#[cfg(all(unix, test, feature = "ui-tests"))]
mod open_tests;
