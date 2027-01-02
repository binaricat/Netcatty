use super::ui_test_support::{offline_window, wait};
use super::*;
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn settings_ai_search_jumps_scroll_and_open_approval_alerts() {
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.simulate_resize(gpui_kit::size(px(980.), px(590.)));
    ui.update(|w, cx| {
        cx.set_global(crate::chrome::i18n::Messages::for_locale("en"));
        view.update(cx, |v, _| {
            // No host binary discovery while checking search navigation.
            for agent in &mut v.state.ai_external_agents {
                agent.probe_request = 1;
                agent.detected_status = "Detected".into();
            }
        });
        w.render_frame(cx);
    });
    macro_rules! search {
        ($label:literal,$id:literal) => {
            ($label, $id, concat!("settings-search-hit-", $id))
        };
    }
    for (query, target, hit) in [
        search!("Providers", "ai-providers"),
        search!("Codex", "ai-codex"),
        search!("Claude Code", "ai-claude"),
        search!("GitHub Copilot CLI", "ai-copilot"),
        search!("Cursor", "ai-cursor"),
        search!("CodeBuddy Code", "ai-codebuddy"),
        search!("Command Blocklist", "ai-safety-blocklist"),
        search!("Tool Access", "ai-tool-access-mode"),
        search!("User Skills", "ai-user-skills"),
        search!("Quick Messages", "ai-quick-messages"),
        search!(
            "Client configuration",
            "ai-external-mcp-client-configuration"
        ),
        search!("Approval alerts", "ai-external-mcp-approval-alert"),
    ] {
        ui.simulate_keystrokes("ctrl-f");
        ui.simulate_input(query);
        wait(&mut ui, query, |ui| ui.debug_bounds(hit).is_some());
        let center = ui.debug_bounds(hit).unwrap().center();
        ui.simulate_click(center, Modifiers::default());
        wait(&mut ui, target, |ui| {
            ui.debug_bounds(target)
                .zip(ui.debug_bounds("settings-scroll-pane"))
                .is_some_and(|(row, pane)| row.top() >= pane.top() && row.top() < pane.bottom())
        });
        assert_eq!(
            ui.read(|cx| view.read(cx).highlighted_anchor_id),
            Some(target)
        );
        if let Some(key @ ("codex" | "claude" | "copilot" | "cursor" | "codebuddy")) = target.strip_prefix("ai-") {
            let dialog = Box::leak(format!("ai-agent-dialog-{key}").into_boxed_str());
            assert!(ui.debug_bounds(dialog).is_some());
            ui.simulate_keystrokes("escape");
            wait(&mut ui, "close agent dialog", |ui| ui.debug_bounds(dialog).is_none());
            ui.simulate_keystrokes("enter");
            wait(&mut ui, "reopen from focused row", |ui| ui.debug_bounds(dialog).is_some());
            ui.simulate_keystrokes("escape");
        }
        if target == "ai-external-mcp-client-configuration" {
            super::ui_test_support::click(&mut ui, "ai-configure-clients-btn");
            wait(&mut ui, "client dialog", |ui| {
                ui.debug_bounds("mcp-connection-details").is_some()
            });
            #[cfg(unix)]
            {
                super::ui_test_support::click(&mut ui, "mcp-details-toggle");
                super::ui_test_support::click(&mut ui, "mcp-client-refresh");
                super::ui_test_support::click(&mut ui, "mcp-details-toggle");
                for id in [
                    "mcp-tab-claude",
                    "mcp-tab-grok",
                    "mcp-tab-cursor",
                    "mcp-tab-other",
                ] {
                    super::ui_test_support::click(&mut ui, id);
                }
                super::ui_test_support::click(&mut ui, "mcp-manual-toggle");
                super::ui_test_support::click(&mut ui, "mcp-tab-other");
                ui.simulate_keystrokes("right");
                wait(&mut ui, "wrap to Codex", |ui| ui.debug_bounds("mcp-format-command").is_some());
                ui.simulate_keystrokes("end");
                wait(&mut ui, "switch back to Other", |ui| ui.debug_bounds("mcp-format-snippet").is_some());
                for (start, end) in [
                    ("mcp-format-snippet", "mcp-format-prompt"),
                    ("mcp-format-command", "mcp-format-snippet"),
                ] {
                    wait(&mut ui, start, |ui| ui.debug_bounds(start).is_some());
                    super::ui_test_support::click(&mut ui, "mcp-format");
                    wait(&mut ui, "format options", |ui| {
                        ui.debug_bounds("mcp-format-popover-option-1").is_some()
                    });
                    ui.simulate_keystrokes("escape");
                    wait(&mut ui, "close only the menu", |ui| {
                        ui.debug_bounds("mcp-format-popover-option-1").is_none()
                            && ui.debug_bounds(start).is_some()
                    });
                    super::ui_test_support::click(&mut ui, "mcp-format");
                    super::ui_test_support::click(&mut ui, "mcp-format-popover-option-1");
                    wait(&mut ui, end, |ui| ui.debug_bounds(end).is_some());
                    if end == "mcp-format-prompt" {
                        super::ui_test_support::click(&mut ui, "mcp-tab-other");
                        assert!(ui.debug_bounds("mcp-format-prompt").is_some());
                        super::ui_test_support::click(&mut ui, "mcp-tab-codex");
                    }
                }
            }
            ui.simulate_keystrokes("escape");
            wait(&mut ui, "client dialog closed", |ui| {
                ui.debug_bounds("mcp-connection-details").is_none()
            });
        }
    }
    assert!(ui.debug_bounds("mcp-approval-alert-choice").is_some());
}

#[cfg(unix)]
#[::core::prelude::v1::test]
#[ignore = "Uses the process-wide loopback server. Run in a separate test process."]
fn isolated_mcp_client_install_rechecks_config_and_preserves_foreign_skill() {
    use super::ui_test_support::click;
    use netcatty_transport::external_mcp_loopback::shared;
    use std::{fs, os::unix::fs::PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("isolated-agent-bin");
    fs::create_dir(&dir).unwrap();
    let cli = dir.join("codex");
    fs::write(&cli, r#"#!/bin/sh
set -eu
case "$1" in
  --version) echo 'codex-cli 1.2.3'; exit 0;;
  mcp) ;;
  *) exit 1;;
esac
case "$2" in
  list) if test -f "$HOME/config"; then cat "$HOME/config"; else echo '[]'; fi;;
  add)
    test "$3" = netcatty-external
    test "$4" = --
    test "$6" = --mcp-stdio
    test "$7" = --client-profile
    test "$#" = 8
    test ! -f "$HOME/config"
    printf '[{"name":"netcatty-external","transport":{"type":"stdio","command":"%s","args":["--mcp-stdio","--client-profile","%s"]}}]' "$5" "$8" > "$HOME/config"
    ;;
  *) exit 1;;
esac
"#).unwrap();
    fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let (handle, view, runtime) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view, TokioRuntime::handle(cx))
    });
    let open = || SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    let skill = root.path().join(".agents/skills/netcatty-mcp/SKILL.md");
    fs::create_dir_all(skill.parent().unwrap()).unwrap();
    fs::write(&skill, "private fixture").unwrap();
    let mut ui = VisualTestContext::from_window(handle, &app);
    let copy_guide = |ui: &mut VisualTestContext, name, button| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| v.capture_mcp_dialog(name, w, cx));
            w.render_frame(cx);
        });
        wait(ui, button, |ui| ui.debug_bounds(button).is_some());
        if name == "skills" {
            ui.update(|w, cx| assert!(view.read(cx).mcp_focus.copy_guide.is_focused(w)));
        }
        click(ui, button);
        let value = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
        click(ui, "ai-mcp-close");
        value
    };
    let prompt_copy = "code-block-tool-access-mcp-prompt-copy";
    let disabled = copy_guide(&mut ui, "prompt", prompt_copy);
    assert!(disabled.contains("External MCP") && !disabled.contains("--mcp-stdio"));
    let guide = copy_guide(&mut ui, "skills", "code-block-cli-skill-file-copy");
    let guide = std::path::Path::new(&guide);
    assert!(guide.starts_with(root.path()) && guide.is_file());
    assert!(guide.with_file_name("references").join("exec.md").is_file());
    // Incomplete guide trees must never offer a stale path to copy.
    fs::remove_file(guide).unwrap();
    ui.update(|w, cx| {
        view.update(cx, |v, cx| v.capture_mcp_dialog("skills", w, cx));
        w.render_frame(cx);
    });
    wait(&mut ui, "unavailable guide", |ui| ui.debug_bounds("ai-skill-unavailable").is_some());
    ui.update(|w, cx| {
        assert!(view.read(cx).mcp_focus.close.is_focused(w));
        cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
    });
    click(&mut ui, "code-block-cli-skill-file-copy");
    ui.update(|w, cx| {
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "sentinel");
        let close = view.read(cx).mcp_focus.close.clone();
        w.focus(&close, cx);
        w.press("shift-tab", cx);
        assert!(view.read(cx).mcp_focus.dismiss_guide.is_focused(w));
        w.press("space", cx);
        w.render_frame(cx);
    });
    assert!(ui.debug_bounds("ai-skill-unavailable").is_none());
    assert!(open().client_profile().is_none());
    assert!(open().toggle_external_mcp(&runtime).unwrap());
    let dialog = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            view.update(cx, |v, cx| v.capture_mcp_dialog("clients", w, cx));
            w.render_frame(cx);
        })
    };
    let status = |ui: &mut VisualTestContext, id: &'static str| {
        wait(ui, id, |u| u.debug_bounds(id).is_some())
    };
    dialog(&mut ui);
    status(&mut ui, "mcp-state-ai.externalMcp.status.conflict");
    click(&mut ui, "mcp-install-client");
    assert!(open().client_profile().is_none());
    assert_eq!(fs::read_to_string(&skill).unwrap(), "private fixture");
    assert!(!dir.join("config").exists());
    fs::remove_file(&skill).unwrap();
    dialog(&mut ui);
    status(&mut ui, "mcp-state-ai.externalMcp.status.notConfigured");
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.client_controls.install.is_focused(w)));
    key(&mut ui, "enter");
    status(&mut ui, "mcp-state-ai.externalMcp.status.configured");
    let config = fs::read_to_string(dir.join("config")).unwrap();
    assert!(config.contains(&open().client_profile().unwrap().to_string()));
    assert!(!config.contains(&shared().bearer_token()));
    assert_eq!(
        fs::read_to_string(&skill).unwrap(),
        crate::runtime::mcp_skill::CONTENT
    );
    click(&mut ui, "mcp-manual-toggle");
    status(&mut ui, "code-block-mcp-client-code-copy");
    click(&mut ui, "code-block-mcp-client-code-copy");
    status(&mut ui, "code-block-mcp-client-code-copied");
    let command = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert!(command.contains(&open().client_profile().unwrap().to_string()));
    assert!(!command.contains(&shared().bearer_token()));
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(750));
    click(&mut ui, "code-block-mcp-client-code-copied");
    ui.cx
        .background_executor
        .advance_clock(std::time::Duration::from_millis(550));
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(
        ui.debug_bounds("code-block-mcp-client-code-copied")
            .is_some()
    );
    status(&mut ui, "code-block-mcp-client-code-copy");
    let ready = copy_guide(&mut ui, "prompt", prompt_copy);
    for part in [
        "netcatty-external",
        "get_environment",
        "--mcp-stdio",
        "--client-profile",
    ] {
        assert!(ready.contains(part));
    }
    assert!(ready.contains(&open().client_profile().unwrap().to_string()));
    assert!(!ready.contains(&shared().bearer_token()));
    shared().stop();
    open().start_external_mcp(&runtime).unwrap();
    dialog(&mut ui);
    status(&mut ui, "mcp-state-ai.externalMcp.status.configured");
    fs::write(dir.join("config"), r#"[{"name":"netcatty-external","transport":{"type":"stdio","command":"other","args":[]}}]"#).unwrap();
    dialog(&mut ui);
    status(&mut ui, "mcp-state-ai.externalMcp.status.conflict");
    click(&mut ui, "mcp-install-client");
    assert!(
        fs::read_to_string(dir.join("config"))
            .unwrap()
            .contains("other")
    );
    assert!(!open().toggle_external_mcp(&runtime).unwrap());
}

#[::core::prelude::v1::test]
fn quick_message_labels_focus_fields_and_reopening_guidance_resets_copy() {
    use super::ui_test_support::{click, scroll_click};
    let root = tempfile::tempdir().unwrap();
    let (app, shell, mut main) = offline_window(root.path());
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    scroll_click(&mut ui, "ai-mcp-guidance");
    ui.update(|w, cx| {
        assert!(view.read(cx).mcp_focus.copy_guide.is_focused(w));
        w.press("tab", cx);
        assert!(view.read(cx).mcp_focus.close.is_focused(w));
        w.press("tab", cx);
        assert!(view.read(cx).mcp_focus.dismiss_guide.is_focused(w));
        w.press("tab", cx);
        assert!(view.read(cx).mcp_focus.copy_guide.is_focused(w));
        w.press("shift-tab", cx);
        assert!(view.read(cx).mcp_focus.dismiss_guide.is_focused(w));
        w.press("tab", cx);
        w.press("enter", cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui
        .debug_bounds("code-block-tool-access-mcp-prompt-copied")
        .is_some());
    let text = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert!(text.contains("get_environment"));
    assert!(!text.contains('\n'), "visual wrapping must not change the copied prompt");
    click(&mut ui, "ai-mcp-close");
    ui.update(|w, cx| {
        assert!(view.read(cx).mcp_focus.guidance.is_focused(w));
        w.press("enter", cx);
    });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
    assert!(ui
        .debug_bounds("code-block-tool-access-mcp-prompt-copy")
        .is_some());
    ui.update(|w, cx| w.press("escape", cx));
    ui.run_until_parked();
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.guidance.is_focused(w)));
    let (select_all, paste) = if cfg!(target_os = "macos") {
        ("cmd-a", "cmd-v")
    } else {
        ("ctrl-a", "ctrl-v")
    };
    scroll_click(&mut ui, "ai-naming-label");
    ui.update(|w, cx| {
        w.press(select_all, cx);
        w.input("Project first", cx);
    });
    scroll_click(&mut ui, "ai-naming-save");
    let naming = || {
        SettingsRuntime::open_in_dir(root.path().to_owned())
            .unwrap()
            .local_ui::<String>("netcatty_ai_title_naming_preference_v1")
            .unwrap()
    };
    assert_eq!(naming(), "Project first");
    scroll_click(&mut ui, "ai-naming-reset");
    assert_eq!(naming(), "");
    scroll_click(&mut ui, "quick-add");
    scroll_click(&mut ui, "quick-name-label");
    // One paste event must update the generated slug after truncating the name.
    ui.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(format!(
            "Project Help {}",
            "猫".repeat(140)
        )))
    });
    ui.simulate_keystrokes(paste);
    ui.run_until_parked();
    let (name, slug, _, _) = ui.read(|cx| view.read(cx).quick_message_draft_for_test(cx).unwrap());
    assert_eq!(name.encode_utf16().count(), 120);
    assert_eq!(slug, "project-help");
    for (id, value) in [
        ("quick-name-label", "My Message"),
        ("quick-slug-label", "myalias"),
        ("quick-description-label", "Short help"),
        ("quick-content-label", "First"),
    ] {
        scroll_click(&mut ui, id);
        ui.update(|w, cx| {
            w.press(select_all, cx);
            w.input(value, cx);
        });
        ui.run_until_parked();
    }
    ui.update(|w, cx| {
        w.press("enter", cx);
        w.input("Second", cx);
    });
    let (name, slug, content, error) =
        ui.read(|cx| view.read(cx).quick_message_draft_for_test(cx).unwrap());
    assert_eq!(name, "My Message");
    assert_eq!(slug, "myalias");
    assert_eq!(content, "First\nSecond");
    assert!(error.is_none());
    scroll_click(&mut ui, "quick-save");
    wait(&mut ui, "saved", |u| {
        u.debug_bounds("quick-row-0").is_some()
    });
    let stored = SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    assert_eq!(
        stored.settings().ai.extras["quickMessages"][0]["description"],
        "Short help"
    );
    app.quit();
}

fn short_tool_window(root: &std::path::Path) -> (
    TestAppContext,
    Entity<crate::chrome::settings::SettingsWindowView>,
    VisualTestContext,
) {
    use super::ui_test_support::{click, scroll_click};
    let (app, shell, mut main) = offline_window(root);
    let (handle, view) = main.update(|w, cx| {
        shell.update(cx, |s, cx| s.open_settings(w, cx));
        let handle = shell.read(cx).settings_window(cx).unwrap();
        let view = handle
            .update(cx, |root, _, cx| {
                root.downcast::<gpui_kit::base::Root>()
                    .unwrap()
                    .read(cx)
                    .view()
                    .clone()
                    .downcast::<crate::chrome::settings::SettingsWindowView>()
                    .unwrap()
            })
            .unwrap();
        (handle, view)
    });
    let mut ui = VisualTestContext::from_window(handle, &app);
    ui.update(|w, cx| w.render_frame(cx));
    click(&mut ui, "settings-tab-ai");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    ui.simulate_resize(gpui_kit::size(px(980.), px(480.)));
    (app, view, ui)
}

fn key(ui: &mut VisualTestContext, key: &str) {
    ui.update(|w, cx| {
        w.press(key, cx);
        w.render_frame(cx);
        w.render_frame(cx);
    });
    ui.run_until_parked();
}

#[::core::prelude::v1::test]
fn behavior_dialog_keyboard_order_tracks_mode_and_reveals_the_active_row() {
    use super::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let (_app, view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-configure-behavior");
    assert_eq!(ui.read(|cx| view.read(cx).mcp_focus.hover.map(|h| h.0)), Some("ai-configure-behavior"));
    ui.simulate_event(MouseMoveEvent {
        position: point(px(450.), px(220.)),
        ..Default::default()
    });
    ui.run_until_parked();
    assert!(ui.read(|cx| view.read(cx).mcp_focus.hover.is_none()));
    let prefs = || crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    key(&mut ui, "enter");
    assert_eq!(ui.read(|cx| view.read(cx).open_select_id.clone()).as_deref(), Some("ai-mcp-alert"));
    key(&mut ui, "escape");
    assert!(ui.debug_bounds("mcp-approval-alert-choice").is_some());
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "up");
    assert_eq!(prefs().external_mcp_config().idle_timeout_ms, 11 * 60_000);
    key(&mut ui, "tab");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.focus_on_open.is_focused(w)));
    key(&mut ui, "space");
    assert!(!prefs().mcp_focus());
    key(&mut ui, "tab");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.silent.is_focused(w)));
    key(&mut ui, "enter");
    assert!(prefs().mcp_silent());
    key(&mut ui, "tab");
    let body = ui.debug_bounds("ai-mcp-dialog-body").unwrap();
    let input = ui.debug_bounds("ai-mcp-session-idle").unwrap();
    assert!(input.top() >= body.top() && input.bottom() <= body.bottom());
    key(&mut ui, "down");
    assert_eq!(prefs().ai_session_idle_minutes(), 479);
    key(&mut ui, "tab");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.close.is_focused(w)));
    key(&mut ui, "tab");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.dismiss_behavior.is_focused(w)));
    key(&mut ui, "tab");
    key(&mut ui, "shift-tab");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.dismiss_behavior.is_focused(w)));
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "enter");
    assert_eq!(ui.read(|cx| view.read(cx).open_select_id.clone()).as_deref(), Some("ai-external-mcp-mode"));
    key(&mut ui, "down");
    key(&mut ui, "enter");
    assert!(ui.debug_bounds("ai-mcp-idle").is_none());
    key(&mut ui, "tab");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.focus_on_open.is_focused(w)));
    key(&mut ui, "escape");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.behavior.is_focused(w)));
    key(&mut ui, "enter");
    assert!(ui.read(|cx| view.read(cx).mcp_focus.hover.is_none()));
    key(&mut ui, "shift-tab");
    key(&mut ui, "space");
    assert!(ui.debug_bounds("mcp-approval-alert-choice").is_none());
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.behavior.is_focused(w)));
}

#[::core::prelude::v1::test]
fn http_keyboard_tracks_conditional_addresses_and_expanded_details() {
    use super::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let (_app, view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-configure-http");
    let prefs = || crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap();
    let active = |ui: &mut VisualTestContext, id: &str| {
        ui.update(|w, cx| {
            let view = view.read(cx);
            let f = &view.mcp_focus.http_controls;
            let handle = match id {
                "enable" => &f.enable,
                "bind" => &f.bind,
                "details" => &f.details,
                "footer" => &view.mcp_focus.close,
                "dismiss" => &f.dismiss,
                "opener" => &view.mcp_focus.http,
                "url" | "toml" => &f.copy[id],
                _ => {
                    let input = UiInputRegistry::input(w.window_handle().window_id(), id, cx).unwrap();
                    assert!(input.read(cx).focus_handle(cx).is_focused(w), "{id}");
                    return;
                }
            };
            assert!(handle.is_focused(w), "{id}");
        });
    };
    let port = "settings.ai.external-mcp.port";
    active(&mut ui, "enable");
    assert_eq!(prefs().http_preferences().address().unwrap().ip(), std::net::Ipv4Addr::LOCALHOST);
    for next in [port, "bind", "details", "footer", "dismiss", "enable"] {
        key(&mut ui, "tab");
        active(&mut ui, next);
    }
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "space");
    assert!(!prefs().http_preferences().enabled);
    assert!(!prefs().http_preferences().allow_custom_bind);
    for next in ["settings.ai.external-mcp.bind", "settings.ai.external-mcp.host", "details"] {
        key(&mut ui, "tab");
        active(&mut ui, next);
    }
    key(&mut ui, "shift-tab");
    key(&mut ui, "shift-tab");
    key(&mut ui, "shift-tab");
    active(&mut ui, "bind");
    key(&mut ui, "space");
    key(&mut ui, "tab");
    active(&mut ui, "details");
    key(&mut ui, "enter");
    assert!(ui.debug_bounds("code-block-url-copy").is_some(), "details did not open");
    for (block, eye) in [
        ("code-block-token-unavailable", "http-token-show"),
        ("code-block-env-unavailable", "http-env-show"),
        ("code-block-claude-unavailable", "http-claude-show"),
        ("code-block-json-unavailable", "http-json-show"),
    ] {
        assert!(ui.debug_bounds(block).is_some(), "{block}");
        assert!(ui.debug_bounds(eye).is_none());
    }
    for width in [980., 540., 980.] {
        ui.simulate_resize(gpui_kit::size(px(width), px(480.)));
        ui.update(|w, cx| {
            w.render_frame(cx);
            w.render_frame(cx);
        });
        let pane = ui.debug_bounds("ai-mcp-dialog-body").unwrap();
        let rotate = ui.debug_bounds("ai-mcp-rotate").unwrap();
        assert!(rotate.right() <= pane.right() - px(24.), "{rotate:?} outside {pane:?}");
    }
    for next in ["url", "toml", "footer", "dismiss", "enable"] {
        key(&mut ui, "tab");
        active(&mut ui, next);
    }
    key(&mut ui, "shift-tab");
    key(&mut ui, "escape");
    active(&mut ui, "opener");
    assert!(!prefs().http_preferences().enabled);
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn client_keyboard_skips_disabled_controls_and_restores_selected_format() {
    use super::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let (_app, view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-configure-clients-btn");
    let active = |ui: &mut VisualTestContext, id: &str| {
        ui.update(|w, cx| {
            let controls = &view.read(cx).mcp_focus;
            let f = &controls.client_controls;
            let handle = match id {
                "codex" => &f.tabs[0],
                "claude" => &f.tabs[1],
                "other" => &f.tabs[4],
                "panel" => &f.panel,
                "manual" => &f.manual,
                "details" => &f.details,
                "refresh" => &f.refresh,
                "close" => &controls.close,
                "dismiss" => &f.dismiss,
                "opener" => &controls.clients,
                _ => &f.copy[id],
            };
            assert!(handle.is_focused(w), "missing focus on {id}");
        });
    };
    active(&mut ui, "codex");
    for (stroke, expected) in [
        ("pagedown", "other"), ("right", "codex"), ("left", "other"),
        ("pageup", "codex"), ("right", "claude"), ("down", "claude"),
        ("shift-right", "claude"), ("end", "other"), ("home", "codex"),
    ] {
        key(&mut ui, stroke);
        active(&mut ui, expected);
    }
    for id in ["panel", "manual", "details", "close", "dismiss", "codex"] {
        key(&mut ui, "tab");
        active(&mut ui, id);
    }
    key(&mut ui, "end");
    active(&mut ui, "other");
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "space");
    assert!(ui.debug_bounds("mcp-format-snippet").is_some());
    key(&mut ui, "tab");
    key(&mut ui, "enter");
    assert_eq!(ui.read(|cx| view.read(cx).open_select_id.clone()).as_deref(), Some("mcp-format"));
    key(&mut ui, "down");
    key(&mut ui, "enter");
    assert!(ui.debug_bounds("mcp-format-prompt").is_some());
    key(&mut ui, "tab");
    active(&mut ui, "mcp-client-code");
    key(&mut ui, "tab");
    active(&mut ui, "details");
    key(&mut ui, "enter");
    for id in ["refresh", "mcp-launcher", "mcp-discovery", "close", "dismiss", "other"] {
        key(&mut ui, "tab");
        active(&mut ui, id);
        if id == "mcp-discovery" {
            let pane = ui.debug_bounds("ai-mcp-dialog-body").unwrap();
            let copy = ui.debug_bounds("code-block-mcp-discovery-copy").unwrap().center();
            assert!(pane.contains(&copy));
        }
    }
    key(&mut ui, "shift-tab");
    key(&mut ui, "space");
    active(&mut ui, "opener");
    key(&mut ui, "enter");
    active(&mut ui, "other");
    assert!(ui.debug_bounds("mcp-format-prompt").is_none());
    assert!(ui.debug_bounds("mcp-client-refresh").is_none());
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "enter");
    assert!(ui.debug_bounds("mcp-format-prompt").is_some());
    key(&mut ui, "escape");
    active(&mut ui, "opener");
    scroll_click(&mut ui, "settings-ai-subtabs-providers");
    scroll_click(&mut ui, "settings-ai-subtabs-tools");
    scroll_click(&mut ui, "ai-configure-clients-btn");
    active(&mut ui, "codex");
    assert!(SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap().client_profile().is_none());
}

#[cfg(unix)]
#[::core::prelude::v1::test]
fn manual_client_refresh_rechecks_all_clis_without_installing_or_registering() {
    use super::ui_test_support::scroll_click;
    use std::{fs, os::unix::fs::PermissionsExt};
    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("isolated-agent-bin");
    fs::create_dir(&bin).unwrap();
    for name in ["codex", "claude", "grok"] {
        let path = bin.join(name);
        fs::write(&path, r#"#!/bin/sh
set -eu
name=${0##*/}
case "$1" in
  --version) echo "$name 1.2.3"; exit 0 ;;
  mcp) ;;
  *) exit 1 ;;
esac
printf '%s\n' "$*" >> "$HOME/$name.calls"
case "$name:$2" in
  claude:get) echo 'No MCP server found with name: netcatty-external'; exit 1 ;;
  codex:list|grok:list) echo '[]' ;;
  *) exit 1 ;;
esac
"#).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let (_app, view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-configure-clients-btn");
    wait(&mut ui, "initial client", |ui| ui.debug_bounds("mcp-state-ai.externalMcp.status.notConfigured").is_some());
    key(&mut ui, "end");
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "space");
    key(&mut ui, "tab");
    ui.update(|w,cx| assert!(view.read(cx).mcp_focus.client_controls.refresh.is_focused(w)));
    key(&mut ui, "enter");
    // Switch while the checks are in flight. The selected tab should update,
    // without launching a second probe or showing the previous client's status.
    key(&mut ui, "shift-tab");
    super::ui_test_support::scroll_click(&mut ui, "mcp-tab-claude");
    wait(&mut ui, "refreshed Claude", |ui| ui.debug_bounds("mcp-state-ai.externalMcp.status.notConfigured").is_some());
    for (name, args, count) in [
        ("codex", "mcp list --json", 2),
        ("claude", "mcp get netcatty-external", 1),
        ("grok", "mcp list --json", 1),
    ] {
        let output = fs::read_to_string(bin.join(format!("{name}.calls"))).unwrap();
        assert_eq!(output.lines().collect::<Vec<_>>(), vec![args; count]);
    }
    assert!(!root.path().join(".agents").exists());
    assert!(SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap().client_profile().is_none());

    let mut other = SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    scroll_click(&mut ui, "mcp-tab-other");
    for reopen in [false, true] {
        let external = uuid::Uuid::new_v4();
        other.update_local_ui::<String>("external_mcp_stdio_profile", |value| *value = external.to_string()).unwrap();
        if reopen {
            key(&mut ui, "enter");
        }
        for _ in 0..3 { key(&mut ui, "tab"); }
        if reopen {
            key(&mut ui, "enter");
        } else {
            key(&mut ui, "tab");
            ui.update(|w, cx| assert!(view.read(cx).mcp_focus.client_controls.refresh.is_focused(w)));
            key(&mut ui, "enter");
        }
        scroll_click(&mut ui, "code-block-mcp-discovery-copy");
        let text = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
        assert_eq!(text, format!("--mcp-stdio --client-profile {external}"));
        assert_eq!(SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap().client_profile(), Some(external));
        key(&mut ui, "escape");
    }
}

#[::core::prelude::v1::test]
fn mcp_clipboard_rejection_survives_poll_and_reopen_until_retry() {
    use super::ui_test_support::scroll_click;
    use crate::chrome::clipboard::RejectWrites;
    let root = tempfile::tempdir().unwrap();
    let (_app, view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-configure-http");
    ui.update(|_, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
        cx.set_global(RejectWrites(true));
    });
    for stroke in ["tab", "tab", "tab", "enter", "tab", "enter"] {
        key(&mut ui, stroke);
    }
    let alert = ui.debug_bounds("ai-http-copy-error").expect("visible copy failure");
    assert!(alert.top() > px(0.) && alert.bottom() < px(480.));
    assert!(ui.debug_bounds("code-block-url-copied").is_none());
    ui.update(|w, cx| {
        assert!(view.read(cx).mcp_focus.http_controls.error.is_focused(w));
        assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), "untouched");
        cx.global_mut::<RejectWrites>().0 = false;
    });
    ui.cx.background_executor.advance_clock(std::time::Duration::from_secs(4));
    ui.run_until_parked();
    assert!(ui.debug_bounds("ai-http-copy-error").is_some());
    super::ui_test_support::click(&mut ui, "ai-mcp-close");
    scroll_click(&mut ui, "ai-configure-http");
    assert!(ui.debug_bounds("ai-http-copy-error").is_some());
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.http_controls.enable.is_focused(w)));
    for stroke in ["tab", "tab", "tab", "enter", "tab", "enter"] {
        key(&mut ui, stroke);
    }
    assert!(ui.debug_bounds("ai-http-copy-error").is_none());
    assert!(ui.debug_bounds("code-block-url-copied").is_some());
    ui.update(|_, cx| {
        assert!(cx.read_from_clipboard().unwrap().text().unwrap().starts_with("http://"));
    });
}

#[::core::prelude::v1::test]
#[ignore = "Uses the process-wide loopback server. Run in a separate test process."]
fn isolated_mcp_prompt_registers_the_copied_stdio_profile_without_http() {
    use super::ui_test_support::scroll_click;
    use netcatty_transport::external_mcp_loopback::shared;
    let root = tempfile::tempdir().unwrap();
    let (_app, _view, mut ui) = short_tool_window(root.path());
    let open = || SettingsRuntime::open_in_dir(root.path().to_owned()).unwrap();
    let runtime = ui.update(|_, cx| TokioRuntime::handle(cx));
    assert!(open().toggle_external_mcp(&runtime).unwrap());
    scroll_click(&mut ui, "ai-mcp-guidance");
    assert!(open().client_profile().is_none());
    key(&mut ui, "enter");
    let text = ui.update(|_, cx| cx.read_from_clipboard().unwrap().text().unwrap());
    assert!(!text.contains(&shared().bearer_token()));
    assert!(text.contains("get_environment"));
    let config: serde_json::Value = serde_json::from_str(&text[text.find('{').unwrap()..=text.rfind('}').unwrap()]).unwrap();
    let entry = &config["mcpServers"]["netcatty-external"];
    assert_eq!(entry["command"], std::env::current_exe().unwrap().to_str().unwrap());
    let profile = open().client_profile().unwrap().to_string();
    assert_eq!(entry["args"], serde_json::json!(["--mcp-stdio", "--client-profile", profile]));
    assert!(shared().http_address().is_none());
    assert!(!open().toggle_external_mcp(&runtime).unwrap());
}

#[::core::prelude::v1::test]
fn mcp_prompt_rejected_copy_clears_success_and_recovers_in_place() {
    use super::ui_test_support::scroll_click;
    use crate::chrome::clipboard::RejectWrites;
    let root = tempfile::tempdir().unwrap();
    let (_app, view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-mcp-guidance");
    key(&mut ui, "enter");
    assert!(ui.debug_bounds("code-block-tool-access-mcp-prompt-copied").is_some());
    ui.update(|_, cx| cx.set_global(RejectWrites(true)));
    key(&mut ui, "enter");
    assert!(ui.debug_bounds("mcp-block-copy-error").is_some());
    assert!(ui.debug_bounds("code-block-tool-access-mcp-prompt-copied").is_none());
    ui.update(|w, cx| {
        assert!(view.read(cx).mcp_focus.copy_guide.is_focused(w));
        cx.global_mut::<RejectWrites>().0 = false;
    });
    key(&mut ui, "enter");
    assert!(ui.debug_bounds("mcp-block-copy-error").is_none());
    assert!(ui.debug_bounds("code-block-tool-access-mcp-prompt-copied").is_some());
}

#[::core::prelude::v1::test]
fn ai_subtabs_keyboard_navigation_wraps_without_changing_on_modified_keys() {
    use crate::chrome::settings::AiSubTab::*;
    let root = tempfile::tempdir().unwrap();
    let (_app, view, mut ui) = short_tool_window(root.path());
    for (stroke, tab) in [
        ("pagedown", Safety), ("right", Providers), ("left", Safety),
        ("pageup", Providers), ("right", Agents), ("down", Agents),
        ("shift-right", Agents), ("end", Safety), ("home", Providers),
    ] {
        key(&mut ui, stroke);
        assert_eq!(ui.read(|cx| view.read(cx).state.ai_sub_tab), tab, "{stroke}");
    }
    let selected = ui.update(|w, cx| w.focused(cx).unwrap());
    key(&mut ui, "tab");
    ui.update(|w, cx| assert_ne!(w.focused(cx).unwrap(), selected));
    key(&mut ui, "shift-tab");
    ui.update(|w, cx| assert_eq!(w.focused(cx).unwrap(), selected));
    key(&mut ui, "end");
    assert_eq!(ui.read(|cx| view.read(cx).state.ai_sub_tab), Safety);
}

#[::core::prelude::v1::test]
fn mcp_short_prompt_reveals_keyboard_copy_and_clipboard_error() {
    use super::ui_test_support::scroll_click;
    use crate::chrome::clipboard::RejectWrites;
    let root = tempfile::tempdir().unwrap();
    let (_app, view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-mcp-guidance");
    ui.simulate_resize(gpui_kit::size(px(540.), px(320.)));
    let visible = |ui: &mut VisualTestContext, id: &'static str| {
        let pane = ui.debug_bounds("ai-mcp-dialog-body").unwrap();
        let item = ui.debug_bounds(id).unwrap();
        assert!(item.top() >= pane.top() && item.bottom() <= pane.bottom(), "{id} {item:?} outside {pane:?}");
    };
    key(&mut ui, "tab");
    ui.update(|w, cx| {
        let f = &view.read(cx).mcp_focus;
        assert!(f.close.is_focused(w));
        let scroll = &f.guide_scroll;
        assert!(scroll.max_offset().y > px(0.));
        scroll.set_offset(point(px(0.), -scroll.max_offset().y));
        w.render_frame(cx);
    });
    key(&mut ui, "shift-tab");
    visible(&mut ui, "code-block-tool-access-mcp-prompt-copy");
    ui.update(|w, cx| {
        let scroll = view.read(cx).mcp_focus.guide_scroll.clone();
        let bottom = -scroll.max_offset().y;
        scroll.set_offset(point(px(0.), bottom));
        w.render_frame(cx);
        w.render_frame(cx);
        assert_eq!(scroll.offset().y, bottom, "manual scrolling must stay put");
    });
    ui.update(|_, cx| cx.set_global(RejectWrites(true)));
    key(&mut ui, "enter");
    visible(&mut ui, "mcp-block-copy-error");
    ui.update(|_, cx| cx.global_mut::<RejectWrites>().0 = false);
    key(&mut ui, "enter");
    visible(&mut ui, "code-block-tool-access-mcp-prompt-copied");
    key(&mut ui, "escape");
    ui.update(|w, cx| assert!(view.read(cx).mcp_focus.guidance.is_focused(w)));
}

#[::core::prelude::v1::test]
fn http_address_drafts_preserve_zone_and_commit_independently_of_port() {
    use super::ui_test_support::scroll_click;
    let root = tempfile::tempdir().unwrap();
    let (_app, _view, mut ui) = short_tool_window(root.path());
    scroll_click(&mut ui, "ai-configure-http");
    ui.update(|w, _| w.activate_window());
    ui.run_until_parked();
    let prefs = || crate::runtime::settings_runtime::SettingsRuntime::open_in_dir(root.path().into()).unwrap().http_preferences();
    let port = "settings.ai.external-mcp.port";
    let bind = "settings.ai.external-mcp.bind";
    let host = "settings.ai.external-mcp.host";
    let edit = |ui: &mut VisualTestContext, name: &'static str, value: &str| {
        ui.update(|w, cx| {
            UiInputRegistry::focus(name,w,cx);
            w.render_frame(cx);
        });
        ui.update(|w,cx| {
            UiInputRegistry::set_value(name,value,w,cx);
            w.render_frame(cx);
        });
        ui.run_until_parked();
        let focused = |ui: &mut VisualTestContext| ui.update(|w, cx| {
            UiInputRegistry::input(w.window_handle().window_id(), name, cx)
                .unwrap().read(cx).focus_handle(cx).is_focused(w)
        });
        assert!(focused(ui), "{name}");
        ui.simulate_keystrokes(if name == port { "enter" } else { "tab" });
        ui.run_until_parked();
        assert!(!focused(ui), "{name}");
    };
    key(&mut ui, "tab");
    key(&mut ui, "tab");
    key(&mut ui, "space");
    edit(&mut ui, host, "invalid%address");
    assert!(!prefs().allow_custom_bind);
    edit(&mut ui, port, " 47392 ");
    assert_eq!(prefs().port, 47392);
    assert!(!prefs().allow_custom_bind);
    ui.update(|w,cx| assert_eq!(UiInputRegistry::value(w.window_handle().window_id(),host,cx),"invalid%address"));
    edit(&mut ui, host, "fe80::1%client0");
    assert_eq!(prefs().client_url().unwrap(), "http://[fe80::1%client0]:47392/mcp");
    edit(&mut ui, port, "70000");
    edit(&mut ui, bind, "fe80::1%3");
    assert_eq!(prefs().client_url().unwrap(), "http://[fe80::1%3]:47392/mcp");
    ui.update(|w,cx| assert_eq!(UiInputRegistry::value(w.window_handle().window_id(),port,cx),"70000"));
    assert!(!prefs().enabled);
}
