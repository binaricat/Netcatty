use super::*;
use netcatty_ui::i18n::Messages;
use std::io::Read;

fn read_certificate(path: &std::path::Path) -> Option<Vec<u8>> {
    if !path.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .ok()?
        .take(65537)
        .read_to_end(&mut bytes)
        .ok()?;
    (1..=65536).contains(&bytes.len()).then_some(bytes)
}

impl NetcattyShell {
    pub(super) fn choose_device_certificate(&mut self, cx: &mut Context<Self>) {
        let panel = &self.side_panel_state.browser;
        let tab = panel.active_tab_id.clone();
        let url = panel.url.clone();
        let owner = self.host_browsers.current.clone();
        if !panel.certificate_retry
            || owner.is_none()
            || !self
                .host_browsers
                .live
                .pages
                .get(&tab)
                .is_some_and(|p| p.web.device_certificate(&url, None))
        {
            return;
        }
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(
                Messages::current(cx)
                    .text("terminal.browser.deviceCert")
                    .into(),
            ),
        });
        cx.spawn(async move |shell, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let data = cx
                .background_executor()
                .spawn(async move { read_certificate(&path) })
                .await;
            let _ = shell.update(cx, |shell, cx| {
                if shell.app_locked
                    || !shell.side_panel_state.open
                    || shell.host_browsers.current != owner
                {
                    return;
                }
                let panel = &mut shell.side_panel_state.browser;
                if !panel.certificate_retry || panel.active_tab_id != tab || panel.url != url {
                    return;
                }
                let Some(page) = shell.host_browsers.live.pages.get_mut(&tab) else {
                    return;
                };
                if !page.web.device_certificate(&url, None) {
                    return;
                }
                if data
                    .as_deref()
                    .is_some_and(|bytes| page.web.device_certificate(&url, Some(bytes)))
                {
                    panel.certificate_retry = false;
                    panel.status_notice = None;
                    page.last_error = None;
                } else {
                    panel.status_notice = Some(
                        Messages::current(cx)
                            .text("terminal.browser.invalidDeviceCert")
                            .into(),
                    );
                }
                cx.notify();
            });
        })
        .detach();
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn browser_device_certificate_file_is_bounded() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("device.pem");
    assert!(read_certificate(directory.path()).is_none());
    for n in [0, 1, 65536, 65537] {
        std::fs::write(&path, vec![0; n]).unwrap();
        assert_eq!(read_certificate(&path).is_some(), (1..=65536).contains(&n));
    }
}
