use super::*;
use crate::shell::ui_test_support::{click, window};
use gpui_kit::test::TestWindowExt;

#[::core::prelude::v1::test]
fn recording_packages_reset_deduplicate_and_support_keyboard_and_root() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = window(profile.path());
    let previous = ui.update(|w, cx| {
        crate::shell::bind_global_keybindings(cx);
        w.focused(cx).unwrap()
    });
    let show = |ui: &mut VisualTestContext| {
        ui.update(|w, cx| {
            shell.update(cx, |s, cx| {
                s.vault_subpages.snippets.packages =
                    ["Ops", "", "Ops", "Ops/Edge"].map(String::from).to_vec();
                s.show_recording_save("await nct.log('test');".into(), w, cx);
                let draft = s.recording_save.as_ref().unwrap();
                assert_eq!(draft.package, "Ops");
                assert!(draft.name.read(cx).value().starts_with("recorded-"));
            });
            w.render_frame(cx);
        });
    };
    show(&mut ui);
    ui.simulate_input("unsaved");
    click(&mut ui, "recording-package");
    assert!(ui.debug_bounds("recording-package-list-option-2").is_some());
    assert!(ui.debug_bounds("recording-package-list-option-3").is_none());
    ui.simulate_keystrokes("escape");
    assert!(ui.debug_bounds("recording-package-list-option-2").is_none());
    assert!(ui.debug_bounds("recording-name").is_some());
    ui.simulate_keystrokes("escape");
    assert!(ui.debug_bounds("recording-name").is_none());
    assert!(ui.update(|w, _| previous.is_focused(w)));
    for (label, package) in [("nested", "Ops/Edge"), ("root", "")] {
        show(&mut ui);
        let all = if cfg!(target_os = "macos") {
            "cmd-a"
        } else {
            "ctrl-a"
        };
        ui.simulate_keystrokes(all);
        ui.simulate_input(label);
        click(&mut ui, "recording-package");
        if package.is_empty() {
            click(&mut ui, "recording-package-list-option-0");
        } else {
            ui.simulate_keystrokes("down enter");
        }
        ui.read(|cx| {
            let draft = shell.read(cx).recording_save.as_ref().unwrap();
            assert_eq!(draft.package, package);
        });
        click(&mut ui, "recording-save-only");
        let vault = VaultRuntime::open_in_dir(profile.path().into(), true).unwrap();
        let entry = vault
            .payload()
            .snippets
            .iter()
            .find(|s| s.label == label)
            .unwrap();
        assert_eq!(entry.package.as_deref(), Some(package));
        assert_eq!(entry.command, "await nct.log('test');");
        if !package.is_empty() {
            assert!(
                vault
                    .payload()
                    .snippet_packages
                    .iter()
                    .any(|path| path == package)
            );
        }
    }
}
