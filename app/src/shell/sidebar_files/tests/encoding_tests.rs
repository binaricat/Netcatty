use super::*;
use crate::chrome::sftp::state::SftpEncoding;

pub(super) fn verify_remote_encoding(
    shell: &Entity<NetcattyShell>,
    ui: &mut VisualTestContext,
    key: &str,
    home: &str,
    ctrl: &LiveSftpController,
) {
    let rt = ui.read(TokioRuntime::handle);
    let id = ui.read(|cx| {
        let tab = shell.read(cx).sftp_state.sidebar.active_tab().unwrap();
        assert_eq!(tab.encoding, SftpEncoding::Utf8, "host filename codec");
        tab.id.clone()
    });
    let base = format!(
        "{}/sftp-fixtures/codec-{}",
        home.trim_end_matches('/'),
        uuid::Uuid::new_v4()
    );
    struct Cleanup<'a>(
        &'a tokio::runtime::Handle,
        &'a LiveSftpController,
        &'a str,
        &'a str,
    );
    impl Drop for Cleanup<'_> {
        fn drop(&mut self) {
            let _ = self.0.block_on(self.1.delete(self.2, self.3, true));
        }
    }
    rt.block_on(ctrl.mkdir(key, &base)).unwrap();
    let _cleanup = Cleanup(&rt, ctrl, key, &base);
    let utf = format!("{base}/é");
    let gb = format!("{base}/茅");
    rt.block_on(ctrl.mkdir(key, &utf)).unwrap();
    rt.block_on(ctrl.write_text_file(key, &format!("{utf}/é.txt"), "昨日"))
        .unwrap();
    let navigate = |ui: &mut VisualTestContext, path: &str| {
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.list_sidebar_directory(&id, path.to_owned(), cx)
            })
        });
    };
    navigate(ui, &utf);
    until(ui, "UTF-8 filename", |ui| {
        ui.debug_bounds("sp-sftp-entry-é.txt").is_some()
    });
    let choose = |ui: &mut VisualTestContext, selector: &'static str| {
        click(ui, "sp-sftp-more");
        click(ui, "sp-sftp-encoding");
        click(ui, selector);
    };
    // The same C3 A9 bytes appear in both the parent and the leaf name.
    click(ui, "sp-sftp-entry-é.txt");
    choose(ui, "sftp-enc-opt-sidebar-GB18030");
    until(ui, "GB18030 filename", |ui| {
        ui.debug_bounds("sp-sftp-entry-茅.txt").is_some()
    });
    ui.read(|cx| {
        let s = shell.read(cx);
        let tab = s.sftp_state.sidebar.active_tab().unwrap();
        assert_eq!(tab.encoding, SftpEncoding::Gb18030);
        assert_eq!(tab.text_encoding, "UTF-8");
        assert_eq!(tab.current_path, gb);
        assert_eq!(tab.history[tab.history_index], gb);
        assert!(tab.selected_names.is_empty());
        assert_eq!(s.sidebar_files.tabs[&id].folder, gb);
        assert!(s.sftp_state.active_popover.is_none());
        assert!(s.sftp_state.raw_entries(key, &utf).is_empty());
    });
    click(ui, "terminal-toolbar-Sftp");
    until(ui, "release inactive file channel", |_| {
        ctrl.session(key).is_err()
    });
    click(ui, "terminal-toolbar-Sftp");
    until(ui, "reopen with pane codec", |ui| {
        ui.debug_bounds("sp-sftp-entry-茅.txt").is_some() && ctrl.session(key).is_ok()
    });
    let path = format!("{gb}/茅.txt");
    assert_eq!(
        rt.block_on(ctrl.read_text_file(key, &path, 512)).unwrap(),
        "昨日"
    );
    rt.block_on(ctrl.write_text_file(key, &path, "今日"))
        .unwrap();
    choose(ui, "sftp-enc-opt-sidebar-Auto");
    until(ui, "auto retains ambiguous GB18030 name", |ui| {
        ui.debug_bounds("sp-sftp-entry-茅.txt").is_some()
            && ui.read(|cx| {
                let tab = shell.read(cx).sftp_state.sidebar.active_tab().unwrap();
                tab.encoding == SftpEncoding::Auto && tab.listing_request.is_none()
            })
    });
    click(ui, "terminal-toolbar-Sftp");
    until(ui, "park Auto pane", |_| ctrl.session(key).is_err());
    click(ui, "terminal-toolbar-Sftp");
    until(ui, "reopen ambiguous Auto directory", |ui| {
        ui.debug_bounds("sp-sftp-entry-茅.txt").is_some() && ctrl.session(key).is_ok()
    });
    assert_eq!(
        rt.block_on(ctrl.read_text_file(key, &path, 512)).unwrap(),
        "今日"
    );
    choose(ui, "sftp-enc-opt-sidebar-UTF-8");
    until(ui, "forced UTF-8 filename", |ui| {
        ui.debug_bounds("sp-sftp-entry-é.txt").is_some()
    });
    assert_eq!(
        rt.block_on(ctrl.read_text_file(key, &format!("{utf}/é.txt"), 512))
            .unwrap(),
        "今日"
    );
    navigate(ui, home);
    until(ui, "home after codec switch", |ui| {
        ui.debug_bounds("sp-sftp-entry-sftp-fixtures").is_some()
    });
}
