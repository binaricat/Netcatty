use super::*;
use crate::chrome::i18n::Messages;
use crate::theme::NetcattyTokens;
use crate::ui_bridge::to_ui_tokens;
use netcatty_domain::models::{
    ScriptLanguage as SavedLanguage, ScriptTrigger, Snippet, SnippetKind,
};
use netcatty_forms::NcInput;
use netcatty_ui::prelude::{
    NcButton, NcButtonVariant, NcDialog,
};

use netcatty_terminal::prompt_security::{self, PromptSecurityFoldState};

struct Recording {
    recorder: Arc<Mutex<ScriptRecorder>>,
    waiting: Option<PromptSecurityFoldState>,
    pending_submits: usize,
    saw_newline_while_pending: bool,
}

#[derive(Default)]
pub(super) struct RecordingSessions {
    active: Mutex<HashMap<String, Arc<Mutex<Recording>>>>,
}

impl RecordingSessions {
    pub fn start(&self, id: &str) {
        self.active.lock().entry(id.to_owned()).or_insert_with(|| {
            let mut recorder = ScriptRecorder::new();
            recorder.start(id);
            Arc::new(Mutex::new(Recording {
                recorder: Arc::new(Mutex::new(recorder)),
                waiting: None,
                pending_submits: 0,
                saw_newline_while_pending: false,
            }))
        });
    }

    pub fn active(&self, id: &str) -> Option<Arc<Mutex<ScriptRecorder>>> {
        Some(self.active.lock().get(id)?.lock().recorder.clone())
    }

    pub(super) fn output(&self, id: &str, bytes: &[u8]) {
        let Some(session) = self.active.lock().get(id).cloned() else { return };
        let mut session = session.lock();
        if session.waiting.is_none() {
            return;
        }
        let slice = if session.pending_submits != 0 {
            if session.saw_newline_while_pending {
                bytes
            } else if let Some(pos) = bytes.iter().position(|b| matches!(*b, b'\r' | b'\n')) {
                session.saw_newline_while_pending = true;
                &bytes[pos..]
            } else {
                // Pre-submit stale prompt echo (no line break yet): do not clear `waiting`.
                return;
            }
        } else {
            bytes
        };
        let previous = session.waiting.as_ref().unwrap();
        let next = prompt_security::fold_terminal_prompt_security_output(
            previous,
            &String::from_utf8_lossy(slice),
        );
        let challenge = next.completed_challenge
            || prompt_security::is_sensitive_terminal_challenge(&next.prompt_text);
        let confirmed = !challenge
            && (prompt_security::is_confirmed_terminal_shell_prompt(
                &next.prompt_text,
                Default::default(),
            ) || netcatty_terminal::compose_context::shell_prompt_marker(&next.prompt_text));
        if confirmed {
            session.waiting = None;
            session.saw_newline_while_pending = false;
        } else {
            session.waiting = Some(next);
        }
    }

    pub fn stop(&self, id: &str) -> Option<Vec<netcatty_transport::script_runner::RecordedStep>> {
        let recorder = self.active.lock().remove(id)?;
        let steps = recorder.lock().recorder.lock().stop();
        Some(steps)
    }
}

/// Captures a terminal's own typed input into that session's recording only. Writes that
/// are not the terminal's own typing (`recorded == false`) never enter a recording.
pub(super) fn observe_recorded_input(
    sessions: &RecordingSessions,
    sid: &str,
    bytes: &bytes::Bytes,
    sensitive: bool,
    recorded: bool,
) -> Option<crate::runtime::terminal_runtime::InputWritten> {
    if !recorded {
        return None;
    }
    let session = sessions.active.lock().get(sid).cloned()?;
    let mut state = session.lock();
    let generation = state.recorder.lock().current_recording(sid)?;
    // The next line can arrive before the transport has even received the challenge.
    let submit = bytes.iter().position(|b| matches!(*b, b'\r' | b'\n'));
    let sensitive = sensitive || state.waiting.is_some()
        || submit.is_some_and(|i| bytes[i+1..].iter().any(|b| !matches!(*b, b'\r' | b'\n')));
    if submit.is_some() {
        state.waiting = Some(Default::default());
        state.pending_submits += 1;
        state.saw_newline_while_pending = false;
    }
    drop(state);
    let bytes = bytes.clone();
    Some(Box::new(move || {
        let mut state = session.lock();
        if submit.is_some() {
            state.pending_submits = state.pending_submits.saturating_sub(1);
            if state.pending_submits == 0 {
                state.saw_newline_while_pending = false;
            }
        }
        state.recorder.lock().input_written(generation, &bytes, sensitive);
    }))
}

pub(super) struct RecordingSave {
    name: Entity<InputState>,
    package: String,
    previous_focus: Option<FocusHandle>,
    code: String,
}

impl NetcattyShell {
    pub(super) fn show_recording_save(
        &mut self,
        code: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_name = format!("recorded-{}", chrono::Utc::now().format("%Y-%m-%d"));
        let name = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(Messages::current(cx).text("scripts.recording.namePlaceholder"));
            input.set_value(default_name, window, cx);
            input
        });
        let previous_focus = window.focused(cx);
        name.read(cx).focus_handle(cx).focus(window, cx);
        self.recording_save = Some(RecordingSave {
            name,
            code,
            package: self
                .vault_subpages
                .snippets
                .packages
                .first()
                .cloned()
                .unwrap_or_default(),
            previous_focus,
        });
        cx.notify();
    }

    fn dismiss_recording_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(draft) = self.recording_save.take() {
            if let Some(previous) = draft.previous_focus.filter(|h| h.is_rendered(window)) {
                previous.focus(window, cx);
            }
            cx.notify();
        }
    }

    fn save_recording(&mut self, edit: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(draft) = &self.recording_save else {
            return;
        };
        let mut name = draft.name.read(cx).value().trim().to_owned();
        if name.is_empty() {
            name = "Recorded script".into();
        }
        let package = draft.package.trim().to_owned();
        let id = uuid::Uuid::new_v4().to_string();
        let snippet = Snippet {
            id: id.clone(),
            label: name.clone(),
            command: draft.code.clone(),
            package: Some(package.clone()),
            targets: Some(vec![]),
            kind: Some(SnippetKind::Script),
            language: Some(SavedLanguage::Javascript),
            trigger: Some(ScriptTrigger::Manual),
            target_groups: None,
            targets_all_hosts: None,
            tags: None,
            shortkey: None,
            no_auto_run: None,
            multi_line_run_mode: None,
            order: None,
            description: None,
            trigger_pattern: None,
            extras: Default::default(),
        };
        let Some(vault) = self.vault_runtime.as_mut() else {
            toast_error("Vault unavailable", None);
            return;
        };
        if let Err(error) = vault.create_snippet(snippet.clone()) {
            toast_error(error.to_string(), None);
            return;
        }
        self.vault_subpages.snippets = vault.to_ui_subpages().snippets;
        Self::refresh_compose_snippets(&self.vault_subpages.snippets, cx);
        self.side_panel_state.scripts.snippets.insert(
            0,
            crate::chrome::side_panel::state::ScriptSnippet {
                id: id.clone(),
                name: name.clone(),
                package_path: package,
                command: draft.code.clone(),
                is_script: true,
            },
        );
        self.dismiss_recording_save(window, cx);
        if edit {
            self.open_quick_script_editor(snippet);
        }
        toast_success(
            Messages::current(cx).format("scripts.recording.savedNamed", &[("name", &name)]),
            None,
        );
        cx.notify();
    }

    pub(super) fn render_recording_save(
        &self,
        tokens: &NetcattyTokens,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let draft = self.recording_save.as_ref()?;
        let ui = to_ui_tokens(tokens);
        let messages = Messages::current(cx);
        let root = messages.text("scripts.recording.rootPackage");
        let mut items = vec![(String::new(), root.to_owned())];
        let mut seen = BTreeSet::new();
        for package in &self.vault_subpages.snippets.packages {
            if !package.is_empty() && seen.insert(package) {
                items.push((package.clone(), package.clone()));
            }
        }
        let weak = cx.entity().downgrade();
        let chooser = crate::chrome::vault::aside::choice::host_choice(
            "recording-package",
            36.,
            draft.package.clone(),
            items,
            &ui,
            move |value, _, cx| {
                let _ = weak.update(cx, |shell, cx| {
                    if let Some(draft) = shell.recording_save.as_mut() {
                        draft.package = value.to_owned();
                        cx.notify();
                    }
                });
            },
        );
        let cancel = cx.listener(|s, _, window, cx| s.dismiss_recording_save(window, cx));
        let weak = cx.entity().downgrade();
        Some(
            div()
                .absolute()
                .inset_0()
                .occlude()
                .on_action(cx.listener(|s, _: &DismissOverlayAction, window, cx| {
                    cx.stop_propagation();
                    s.dismiss_recording_save(window, cx);
                }))
                .child(
                    NcDialog::new(
                        "recording-save",
                        messages.text("scripts.recording.saveTitle"),
                        &ui,
                    )
                    .width(672.)
                    .on_dismiss(move |window, cx| {
                        let _ = weak.update(cx, |s, cx| s.dismiss_recording_save(window, cx));
                    })
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(12.))
                            .child(
                                div()
                                    .debug_selector(|| "recording-name".into())
                                    .child(NcInput::new(&draft.name, &ui)),
                            )
                            .child(chooser)
                            .child(
                                div()
                                    .id("recording-code")
                                    .debug_selector(|| "recording-code".into())
                                    .w_full()
                                    .max_h(px(192.))
                                    .overflow_y_scroll()
                                    .p(px(12.))
                                    .rounded(px(4.))
                                    .bg(ui.secondary.opacity(0.4))
                                    .text_xs()
                                    .text_color(ui.foreground)
                                    .whitespace_normal()
                                    .font_family(crate::theme::MONO_FONT_FAMILY)
                                    .child(draft.code.clone()),
                            ),
                    )
                    .footer(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(
                                NcButton::new("recording-cancel", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .label(messages.text("common.cancel"))
                                    .on_click(cancel),
                            )
                            .child(
                                NcButton::new("recording-save-only", &ui)
                                    .variant(NcButtonVariant::Outline)
                                    .label(messages.text("scripts.recording.save"))
                                    .on_click(
                                        cx.listener(|s, _, window, cx| s.save_recording(false, window, cx)),
                                    ),
                            )
                            .child(
                                NcButton::new("recording-save-edit", &ui)
                                    .label(messages.text("scripts.recording.saveAndEdit"))
                                    .on_click(
                                        cx.listener(|s, _, window, cx| s.save_recording(true, window, cx)),
                                    ),
                            ),
                    ),
                )
                .into_any_element(),
        )
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use super::*;
    use crate::shell::ui_test_support::{click, window};
    use gpui_kit::test::TestWindowExt;

    #[::core::prelude::v1::test]
    fn recording_waits_for_confirmed_prompt_after_submit() {
        use netcatty_transport::script_runner::{steps_to_code, ScriptLanguage};
        let sessions = RecordingSessions::default();
        sessions.start("s");
        let write = |data: &'static [u8]| {
            observe_recorded_input(&sessions, "s", &bytes::Bytes::from_static(data), false, true).unwrap()
        };
        let first = write(b"begin\r");
        sessions.output("s", b"old $ ");
        let early = write(b"early\r");
        first();
        early();
        sessions.output("s", b"\r\nPass");
        write(b"part")();
        sessions.output("s", b"word:\r\n");
        write(b"ial\r")();
        sessions.output("s", b"\r\nlab $ ");
        write(b"normal\r")();
        let code = steps_to_code(&sessions.stop("s").unwrap(), ScriptLanguage::JavaScript);
        assert!(code.contains("begin") && code.contains("normal"));
        assert!(!code.contains("early") && !code.contains("partial"));
        assert_eq!(code.matches("Enter sensitive value").count(), 2);
    }

    #[::core::prelude::v1::test]
    fn native_recording_save_can_cancel_persist_and_reopen_for_editing() {
        let storage =
            std::env::temp_dir().join(format!("nct-record-save-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&storage).unwrap();
        let (mut app, shell, mut ui) = window(&storage);
        let show = |ui: &mut VisualTestContext| {
            ui.update(|w, cx| {
                shell.update(cx, |s, cx| {
                    s.show_recording_save("await log('recording-preview');".into(), w, cx)
                });
                w.render_frame(cx);
            })
        };
        show(&mut ui);
        let preview_bounds = ui
            .debug_bounds("recording-code")
            .expect("recorded script code preview block must be rendered");
        assert!(preview_bounds.size.height > px(0.) && preview_bounds.size.height <= px(192.));
        click(&mut ui, "recording-cancel");
        assert!(ui.debug_bounds("recording-name").is_none());
        let read = || {
            VaultRuntime::open_in_dir(storage.clone(), true)
                .unwrap()
                .payload()
                .snippets
                .clone()
        };
        let before = read().len();
        let select_all = if cfg!(target_os = "macos") { "cmd-a" } else { "ctrl-a" };
        for (name, action) in [
            ("First recording", "recording-save-only"),
            ("Second recording", "recording-save-edit"),
        ] {
            show(&mut ui);
            click(&mut ui, "recording-name");
            ui.simulate_keystrokes(select_all);
            ui.simulate_input(name);
            click(&mut ui, action);
            let saved = read();
            let entry = saved
                .iter()
                .find(|entry| entry.label == name)
                .expect("named recording on disk");
            assert_eq!(entry.kind, Some(SnippetKind::Script));
            assert_eq!(entry.language, Some(SavedLanguage::Javascript));
            assert_eq!(entry.trigger, Some(ScriptTrigger::Manual));
            assert_eq!(entry.command, "await log('recording-preview');");
            if action == "recording-save-edit" {
                let prefix = ui.update(|_, cx| {
                    shell
                        .read(cx)
                        .quick_script_editor
                        .as_ref()
                        .unwrap()
                        .prefix
                        .clone()
                });
                let bounds = ui.debug_bounds("quick-script-pane").unwrap();
                let viewport = ui.update(|w, _| w.viewport_size());
                assert!(bounds.size.width <= px(1024.));
                assert!(
                    (f32::from(bounds.size.height) - f32::from(viewport.height) * 0.85).abs() < 2.
                );
                click(&mut ui, "quick-script-name");
                ui.simulate_keystrokes(select_all);
                ui.simulate_input("Edited recording");
                ui.update(|w, cx| {
                    UiInputRegistry::set_value(
                        &format!("{prefix}code"),
                        "await nct.log('edited');",
                        w,
                        cx,
                    );
                    w.render_frame(cx);
                });
                click(&mut ui, "quick-script-save");
                assert!(ui.debug_bounds("quick-script-pane").is_none());
                let saved = read().into_iter().find(|s| s.id == entry.id).unwrap();
                assert_eq!(saved.label, "Edited recording");
                assert_eq!(saved.command, "await nct.log('edited');");
                ui.update(|w, cx| {
                    shell.update(cx, |s, cx| {
                        s.open_quick_script_editor(saved);
                        cx.notify();
                    });
                    w.render_frame(cx);
                });
                click(&mut ui, "quick-script-name");
                ui.simulate_keystrokes(select_all);
                ui.simulate_input("Discard this change");
                click(&mut ui, "quick-script-close");
                assert_eq!(
                    read().into_iter().find(|s| s.id == entry.id).unwrap().label,
                    "Edited recording"
                );
            }
        }
        assert_eq!(read().len(), before + 2);
        app.quit();
        std::fs::remove_dir_all(storage).unwrap();
    }

    #[::core::prelude::v1::test]
    fn independently_started_recordings_do_not_mix_or_accept_delayed_writes() {
        let sessions = RecordingSessions::default();
        sessions.start("a");
        sessions.start("b");
        let a = sessions.active("a").unwrap();
        let b = sessions.active("b").unwrap();
        let revision = a.lock().current_recording("a").unwrap();
        a.lock().record_input("first\r", false);
        b.lock().record_input("second\r", false);
        assert_eq!(sessions.stop("a").unwrap().len(), 2);
        sessions.start("a");
        a.lock().input_written(revision, b"late\r", false);
        assert!(sessions.stop("a").unwrap().is_empty());
        assert_eq!(sessions.stop("b").unwrap().len(), 2);
    }

    #[::core::prelude::v1::test]
    fn sensitive_input_never_reaches_generated_code_and_sessions_stay_separate() {
        use netcatty_transport::script_runner::{steps_to_code, ScriptLanguage};
        let sessions = RecordingSessions::default();
        sessions.start("a");
        sessions.start("b");
        let a = sessions.active("a").unwrap();
        let b = sessions.active("b").unwrap();
        let a_generation = a.lock().current_recording("a").unwrap();
        let b_generation = b.lock().current_recording("b").unwrap();
        a.lock().input_written(a_generation, b"sudo ls\r", false);
        a.lock().input_written(a_generation, b"hunter2\r", true);
        b.lock().input_written(b_generation, b"whoami\r", false);
        b.lock().input_written(b_generation, b"hunter2\r", true);
        let a_code = steps_to_code(&sessions.stop("a").unwrap(), ScriptLanguage::JavaScript);
        let b_code = steps_to_code(&sessions.stop("b").unwrap(), ScriptLanguage::JavaScript);
        assert!(a_code.contains("sudo ls"));
        assert!(!a_code.contains("whoami"));
        assert!(b_code.contains("whoami"));
        assert!(!b_code.contains("sudo ls"));
        for code in [&a_code, &b_code] {
            assert!(!code.contains("hunter2"));
            assert_eq!(code.matches("Enter sensitive value").count(), 1);
        }
    }

    struct LivePtySession {
        adapter: Arc<crate::runtime::terminal_runtime::LiveTerminalAdapter>,
        engine: Arc<netcatty_terminal::TerminalEngine>,
        _pty: Arc<netcatty_transport::local_pty::LocalPtyTransport>,
    }

    fn spawn_live_pty_session(
        rt: &tokio::runtime::Runtime,
        sessions: &Arc<RecordingSessions>,
        sid: &str,
        script: &str,
    ) -> LivePtySession {
        use crate::runtime::terminal_runtime::{LiveTerminalAdapter, TerminalInputObserver};
        use netcatty_transport::local_pty::LocalPtyTransport;
        use netcatty_transport::{LocalPtyConfig, TerminalTransport, TransportEvent};
        use netcatty_terminal::TerminalEngine;
        let observer: TerminalInputObserver = {
            let sessions = Arc::clone(sessions);
            Arc::new(move |sid: &str, bytes: &bytes::Bytes, sensitive: bool, recorded: bool| {
                observe_recorded_input(&sessions, sid, bytes, sensitive, recorded)
            })
        };
        sessions.start(sid);
        let adapter = LiveTerminalAdapter::new_with_hooks(
            rt.handle().clone(),
            sid.to_owned(),
            Some(observer),
        );
        let engine = Arc::new(TerminalEngine::new(120, 24, 500));
        let pty = Arc::new(
            LocalPtyTransport::spawn(LocalPtyConfig {
                session_id: sid.to_owned(),
                program: Some("/bin/bash".into()),
                args: vec!["-c".into(), script.into()],
                cols: 120,
                rows: 24,
                term: "xterm-256color".into(),
                ..LocalPtyConfig::default()
            })
            .expect("spawn local bash PTY"),
        );
        let rx = pty.events();
        adapter.attach_transport(pty.clone());
        let engine_bg = Arc::clone(&engine);
        let recordings = Arc::clone(sessions);
        let id = sid.to_owned();
        rt.spawn(async move {
            while let Ok(event) = rx.recv().await {
                if let TransportEvent::Output(bytes) = event {
                    recordings.output(&id, &bytes);
                    engine_bg.feed_bytes(&bytes);
                }
            }
        });
        LivePtySession { adapter, engine, _pty: pty }
    }

    fn type_keystrokes(session: &LivePtySession, text: &str) {
        use netcatty_terminal::TerminalByteSink;
        let bytes = bytes::Bytes::from(text.to_owned());
        let sensitive = session.engine.typed_input_sensitivity(&bytes);
        session.adapter.send_user_input(bytes, sensitive);
    }

    fn wait_until_live(what: &str, ready: &dyn Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while !ready() {
            assert!(std::time::Instant::now() < deadline, "timed out waiting for {what}");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }

    #[::core::prelude::v1::test]
    fn live_pty_password_prompts_record_per_session_without_plaintext() {
        use netcatty_transport::script_runner::{steps_to_code, ScriptLanguage};
        use netcatty_terminal::TerminalByteSink;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let sessions = Arc::new(RecordingSessions::default());
        const SECRET_A: &str = "S3cret-A-123";
        const SECRET_B: &str = "S3cret-B-456";
        const MARK_A: &str = "cmd-marker-A";
        const MARK_B: &str = "cmd-marker-B";
        let script = "read -s -p 'Password: ' p; echo; printf 'user@host:~$ '; read -r cmd; echo got:$cmd";

        let a = spawn_live_pty_session(&rt, &sessions, "sess-A", script);
        let b = spawn_live_pty_session(&rt, &sessions, "sess-B", script);
        for live in [&a, &b] {
            wait_until_live("password prompt", &|| {
                live.engine.screen_snapshot_text(24).contains("Password:")
                    && live.engine.is_sensitive_input()
            });
        }
        type_keystrokes(&a, &format!("{SECRET_A}\r"));
        type_keystrokes(&b, &format!("{SECRET_B}\r"));
        for live in [&a, &b] {
            wait_until_live("shell prompt after password", &|| {
                live.engine.screen_snapshot_text(24).contains("user@host:~$")
            });
            assert!(
                !live.engine.is_sensitive_input(),
                "Enter must release the password latch before any shell prompt"
            );
        }
        type_keystrokes(&a, &format!("echo {MARK_A}\r"));
        type_keystrokes(&b, &format!("echo {MARK_B}\r"));
        for (live, mark) in [(&a, MARK_A), (&b, MARK_B)] {
            wait_until_live("echoed command", &|| {
                live.engine.screen_snapshot_text(24).contains(&format!("got:echo {mark}"))
            });
        }

        let a_code = steps_to_code(&sessions.stop("sess-A").unwrap(), ScriptLanguage::JavaScript);
        let b_code = steps_to_code(&sessions.stop("sess-B").unwrap(), ScriptLanguage::JavaScript);
        if let Some(dir) = std::env::var_os("NETCATTY_PTY_EVIDENCE_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("recording-A.js"), &a_code).unwrap();
            std::fs::write(dir.join("recording-B.js"), &b_code).unwrap();
            std::fs::write(dir.join("screen-A.txt"), a.engine.screen_snapshot_text(24)).unwrap();
            std::fs::write(dir.join("screen-B.txt"), b.engine.screen_snapshot_text(24)).unwrap();
        }
        assert!(
            a_code.contains(&format!("sendLine(\"echo {MARK_A}\")")),
            "session A recording lacks its command as plaintext:\n{a_code}"
        );
        assert!(
            b_code.contains(&format!("sendLine(\"echo {MARK_B}\")")),
            "session B recording lacks its command as plaintext:\n{b_code}"
        );
        assert!(!a_code.contains(MARK_B) && !b_code.contains(MARK_A));
        for code in [&a_code, &b_code] {
            assert!(!code.contains(SECRET_A) && !code.contains(SECRET_B), "plaintext password in recording:\n{code}");
            assert_eq!(code.matches("Enter sensitive value").count(), 1);
        }
    }

    #[::core::prelude::v1::test]
    fn live_pty_completion_write_mid_password_keeps_latch_and_remainder_out_of_recording() {
        use netcatty_transport::script_runner::{steps_to_code, ScriptLanguage};
        use netcatty_terminal::TerminalByteSink;

        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let sessions = Arc::new(RecordingSessions::default());
        const MARK: &str = "cmd-marker-C";
        let script = "read -s -p 'Password: ' p; echo; printf 'user@host:~$ '; read -r cmd; echo got:$cmd";
        let session = spawn_live_pty_session(&rt, &sessions, "sess-C", script);
        wait_until_live("password prompt", &|| {
            session.engine.screen_snapshot_text(24).contains("Password:")
                && session.engine.is_sensitive_input()
        });
        type_keystrokes(&session, "S3cret-");
        assert!(session.engine.is_sensitive_input(), "a typed password prefix must keep the latch");
        let completion = bytes::Bytes::from_static(b"A-123");
        session.adapter.send_user_input(completion, session.engine.is_sensitive_input());
        assert!(
            session.engine.is_sensitive_input(),
            "a completion-accept write must not release the password latch"
        );
        type_keystrokes(&session, "\r");
        wait_until_live("shell prompt after password", &|| {
            session.engine.screen_snapshot_text(24).contains("user@host:~$")
        });
        assert!(!session.engine.is_sensitive_input(), "Enter must release the latch");
        type_keystrokes(&session, &format!("echo {MARK}\r"));
        wait_until_live("echoed command", &|| {
            session.engine.screen_snapshot_text(24).contains(&format!("got:echo {MARK}"))
        });

        let code = steps_to_code(&sessions.stop("sess-C").unwrap(), ScriptLanguage::JavaScript);
        for leaked in ["S3cret", "A-123"] {
            assert!(!code.contains(leaked), "password remainder leaked into the recording:\n{code}");
        }
        assert!(code.contains(&format!("sendLine(\"echo {MARK}\")")), "command after Enter not plaintext:\n{code}");
        assert_eq!(code.matches("Enter sensitive value").count(), 1);
    }

    #[::core::prelude::v1::test]
    fn fast_prompt_arriving_before_input_written_callback_does_not_false_mask_next_command() {
        use netcatty_transport::script_runner::{steps_to_code, ScriptLanguage};
        let sessions = RecordingSessions::default();
        sessions.start("s");
        let write = |data: &'static [u8]| {
            observe_recorded_input(&sessions, "s", &bytes::Bytes::from_static(data), false, true).unwrap()
        };
        let first = write(b"echo ok\r");
        // Fast remote echo + next shell prompt arrives BEFORE InputWritten callback runs.
        sessions.output("s", b"echo ok\r\nuser@host:~$ ");
        first();
        write(b"echo second\r")();
        let code = steps_to_code(&sessions.stop("s").unwrap(), ScriptLanguage::JavaScript);
        assert!(code.contains("echo ok"), "first command missing:\n{code}");
        assert!(code.contains("echo second"), "second command was falsely masked:\n{code}");
        assert_eq!(code.matches("Enter sensitive value").count(), 0);
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod package_tests;
