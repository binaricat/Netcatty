use crate::chrome::editor::application_picker::{options, choose};
#[cfg(test)]
mod tests {
    use super::options;

    #[test]
    fn open_with_platform_filters() {
        let (directory, label, extensions) = options("windows");
        assert_eq!(directory, r"C:\Program Files");
        assert_eq!(label, "Executables");
        assert_eq!(extensions, ["exe", "com", "bat", "cmd"]);
        assert_eq!(options("macos"), ("/Applications", "Applications", &["app"][..]));
        assert_eq!(options("linux"), ("/usr/bin", "All Files", &["*"][..]));
    }

    #[cfg(feature = "ui-tests")]
    #[test]
    fn open_with_retries_after_cancel_and_empty_selection() {
        use futures::FutureExt as _;

        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
        let mut pick = |response| {
            let pending = ui.update(|window, cx| {
                shell.update(cx, |_, cx| super::choose(window, cx))
            });
            assert!(app.did_prompt_for_paths());
            app.simulate_path_prompt_response(|opts| {
                assert!(opts.files && !opts.directories && !opts.multiple);
                response
            });
            ui.run_until_parked();
            pending.now_or_never().expect("picker did not finish").unwrap()
        };
        assert_eq!(pick(None), None);
        assert_eq!(pick(Some(Vec::new())), None);

        // TestPlatform returns supplied paths without applying native extension filters.
        for extension in options("windows").2 {
            let path = root.path().join(format!("应用 & Viewer.{extension}"));
            assert_eq!(pick(Some(vec![path.clone()])), Some(path));
        }
    }

    #[cfg(feature = "ui-tests")]
    #[test]
    fn opener_cycles_choices_and_restores_after_picker_cancel() {
        use gpui_kit::{test::TestWindowExt, KeyDownEvent, KeyUpEvent, Keystroke, VisualTestContext};
        let root = tempfile::tempdir().unwrap();
        let (app, shell, mut ui) = crate::shell::ui_test_support::offline_window(root.path());
        crate::shell::ui_test_support::click(&mut ui, "root-tab-sftp");
        let open = |ui: &mut VisualTestContext, name: &str| {
            ui.update(|window, cx| {
                shell.update(cx, |view, cx| {
                    view.editor_state.open_file_opener_dialog(name, "unused", "local", "Local");
                    cx.notify();
                });
                window.render_frame(cx);
            });
            ui.run_until_parked();
        };
        let press = |ui: &mut VisualTestContext, key: &'static str| {
            let keystroke = Keystroke::parse(key).unwrap();
            ui.simulate_event(KeyDownEvent {
                keystroke: keystroke.clone(), is_held: false, prefer_character_input: false,
            });
            ui.simulate_event(KeyUpEvent { keystroke });
            ui.run_until_parked();
            ui.update(|w, cx| w.render_frame(cx));
        };
        let choice = |ui: &mut VisualTestContext| {
            ui.read(|cx| shell.read(cx).editor_state.file_opener.as_ref().map(|d| d.remember_choice))
        };
        open(&mut ui, "draft.txt");
        assert_eq!(choice(&mut ui), Some(true));
        for key in ["shift-tab", "tab", "tab", "tab", "space"] {
            press(&mut ui, key);
        }
        assert_eq!(choice(&mut ui), Some(false));
        press(&mut ui, "enter");
        assert_eq!(choice(&mut ui), Some(false), "Enter must not activate a checkbox");
        press(&mut ui, "tab");
        press(&mut ui, "enter");
        assert_eq!(choice(&mut ui), None);
        open(&mut ui, "draft.png");
        press(&mut ui, "enter");
        assert!(app.did_prompt_for_paths());
        for key in ["escape", "tab", "space"] {
            press(&mut ui, key);
        }
        assert_eq!(choice(&mut ui), Some(true));
        app.simulate_path_prompt_response(|_| None);
        ui.run_until_parked();
        assert_eq!(choice(&mut ui), Some(true));
        // Native cancellation leaves focus on Choose Application.
        press(&mut ui, "tab");
        press(&mut ui, "space");
        assert_eq!(choice(&mut ui), Some(false));
        press(&mut ui, "escape");
        assert_eq!(choice(&mut ui), None);
    }
}
