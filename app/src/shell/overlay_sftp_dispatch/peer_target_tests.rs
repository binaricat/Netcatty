use super::*;
use crate::chrome::sftp::state::{SftpTransferDirection, LOCAL_FS_KEY};

fn press(ui: &mut VisualTestContext, key: &'static str) {
    let keystroke = Keystroke::parse(key).unwrap();
    ui.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    ui.simulate_event(KeyUpEvent { keystroke });
    ui.run_until_parked();
    ui.update(|w, cx| w.render_frame(cx));
}

#[::core::prelude::v1::test]
fn peer_completion_only_refreshes_owner_but_target_opens_in_observer() {
    let profile = tempfile::tempdir().unwrap();
    let (app, owner, mut main) = offline_window(profile.path());
    app.background_executor.allow_parking();
    let (peer, mut ui) = open_peer(&app, &owner, profile.path());
    let dest = profile.path().join("目录 #1");
    std::fs::create_dir(&dest).unwrap();
    let file = dest.join("hello.txt");
    let dir = dest.to_str().unwrap();
    let source = profile.path().join("source");
    std::fs::write(&source, b"hello").unwrap();
    for entity in [&owner, &peer] {
        main.update(|_, cx| {
            entity.update(cx, |s, cx| {
                s.sftp_state.connect_initial_local_if_empty();
                let tab = s.sftp_state.left.active_tab_mut().unwrap();
                tab.navigate_to(dir);
                tab.confirm_directory();
                s.sftp_state
                    .set_directory_entries(LOCAL_FS_KEY, dir, vec![]);
                s.sftp_local_loaded = true;
                cx.notify();
            })
        });
    }
    let (ctrl, rt) = main.update(|_, cx| {
        (
            owner.read(cx).sftp_controller.clone(),
            TokioRuntime::handle(cx),
        )
    });
    rt.block_on(ctrl.transfer_file(
        "local-peer".into(),
        LOCAL_FS_KEY,
        LOCAL_FS_KEY,
        source.to_str().unwrap(),
        file.to_str().unwrap(),
        LOCAL_FS_KEY,
        LOCAL_FS_KEY,
        None,
    ))
    .unwrap();
    wait(
        &mut ui,
        "owner refreshed and peer received completion",
        |ui| {
            ui.read(|cx| {
                owner
                    .read(cx)
                    .sftp_state
                    .raw_entries(LOCAL_FS_KEY, dir)
                    .iter()
                    .any(|e| e.name == "hello.txt")
                    && peer
                        .read(cx)
                        .sftp_state
                        .transfers
                        .iter()
                        .any(|t| t.id == "local-peer" && t.status == SftpTransferStatus::Completed)
            })
        },
    );
    ui.read(|cx| {
        let state = &peer.read(cx).sftp_state;
        assert!(state.transfer_refreshes.is_empty());
        assert!(state.raw_entries(LOCAL_FS_KEY, dir).is_empty());
    });
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-title-local-peer");
    assert_eq!(
        app.opened_url(),
        Some(url::Url::from_directory_path(&dest).unwrap().to_string())
    );
    assert_eq!(std::fs::read(file).unwrap(), b"hello");
}

#[::core::prelude::v1::test]
fn center_keyboard_reaches_completed_and_hidden_work_after_visible_rows() {
    let profile = tempfile::tempdir().unwrap();
    let (_app, shell, mut ui) = offline_window(profile.path());
    ui.update(|_, cx| {
        shell.update(cx, |s, cx| {
            let mut visible = SftpWorkspaceState::seeded_for_test().transfers.remove(0);
            visible.direction = SftpTransferDirection::Download;
            visible.status = SftpTransferStatus::Completed;
            visible.id = "primary".into();
            visible.details = Default::default();
            let mut background = visible.clone();
            background.id = "background".into();
            background.details.start_time = 10;
            background.details.background = true;
            s.sftp_state.transfers = vec![background, visible];
            cx.notify();
        })
    });
    click(&mut ui, "top-tabs-transfers");
    click(&mut ui, "tc-bucket-Attention");
    press(&mut ui, "tab");
    press(&mut ui, "enter");
    assert!(ui.debug_bounds("tc-bucket-underline-Completed").is_some());
    assert!(ui.debug_bounds("tc-row-background").is_none());
    click(&mut ui, "tc-copy-primary");
    press(&mut ui, "tab");
    press(&mut ui, "tab");
    press(&mut ui, "space");
    let hidden = ui
        .debug_bounds("tc-row-background")
        .expect("show background from keyboard");
    assert!(hidden.origin.y > ui.debug_bounds("tc-row-primary").unwrap().origin.y);
}
