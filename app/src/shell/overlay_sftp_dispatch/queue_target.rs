use super::*;
use crate::chrome::sftp::state::QueueTarget;

impl NetcattyShell {
    pub(in crate::shell) fn open_transfer_directory(
        &self,
        directory: String,
        cx: &mut Context<Self>,
    ) {
        // GPUI's URL API cannot report a rejected launch. Wait for the system
        // file manager off the UI thread, including the check for a stale mount.
        #[cfg(not(test))]
        self.launch_transfer_directory(directory, |path| open::that(path), cx);

        // Keep native test clicks inside GPUI's recording platform.
        #[cfg(test)]
        {
            let path = std::path::Path::new(&directory);
            if let Some(url) = path
                .is_dir()
                .then(|| url::Url::from_directory_path(path).ok())
                .flatten()
            {
                cx.open_url(url.as_str());
            } else {
                Self::transfer_open_failed(cx);
            }
        }
    }

    fn launch_transfer_directory(
        &self,
        directory: String,
        open: impl FnOnce(&std::path::Path) -> std::io::Result<()> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        let launched = cx.background_executor().spawn(async move {
            let path = std::path::Path::new(&directory);
            path.is_absolute() && path.is_dir() && open(path).is_ok()
        });
        cx.spawn(async move |this, cx| {
            if !launched.await {
                let _ = this.update(cx, |_, cx| Self::transfer_open_failed(cx));
            }
        })
        .detach();
    }

    fn transfer_open_failed(cx: &App) {
        crate::chrome::overlays::toast_error(
            netcatty_ui::i18n::Messages::current(cx).text("sftp.transfers.openTargetFolderError"),
            Some("SFTP".into()),
        );
    }

    pub(super) fn reveal_queue_target(&mut self, id: &str, sidebar: bool, cx: &mut Context<Self>) {
        let state = &self.sftp_state;
        let Some(item) = state.transfers.iter().find(|row| row.id == id) else {
            return;
        };
        let Some(target) = state.queue_target(item, sidebar) else {
            return;
        };
        let directory = item.target_directory();
        match target {
            QueueTarget::Local => self.open_transfer_directory(directory, cx),
            QueueTarget::Connected(side, tab_id) => {
                let pane = self.sftp_state.pane_mut(side);
                let Some(tab) = pane.tabs.iter_mut().find(|tab| tab.id == tab_id) else {
                    return;
                };
                let key = tab.fs_key.clone();
                if self.sftp_controller.session(&key).is_err() {
                    return;
                }
                tab.navigate_to(&directory);
                let path = tab.current_path.clone();
                // The listing request captures the active tab ID synchronously,
                // then checks that ID and the session when the response arrives.
                // Preserve the visible tab and keyboard focus for background targets.
                let previous = std::mem::replace(&mut pane.active_tab_id, tab_id);
                self.refresh_sftp_dir(side, key, path, cx);
                self.sftp_state.pane_mut(side).active_tab_id = previous;
                cx.notify();
            }
        }
    }
}

#[cfg(all(test, feature = "ui-tests"))]
mod tests {
    use crate::chrome::overlays::{ToastHub, ToastKind};
    use crate::shell::ui_test_support::{offline_window, wait};
    use std::sync::mpsc;

    #[::core::prelude::v1::test]
    fn queue_local_folder_surfaces_launcher_failure_without_recreating_missing_directories() {
        let root = tempfile::tempdir().unwrap();
        let (_app, shell, mut ui) = offline_window(root.path());
        let folder = root.path().join("资料 #100%");
        std::fs::create_dir(&folder).unwrap();
        let (sender, receiver) = mpsc::channel();
        let message = ui.read(|cx| {
            netcatty_ui::i18n::Messages::current(cx).text("sftp.transfers.openTargetFolderError")
        });
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.launch_transfer_directory(
                    folder.display().to_string(),
                    move |path| {
                        sender.send(path.to_owned()).unwrap();
                        Err(std::io::ErrorKind::PermissionDenied.into())
                    },
                    cx,
                );
            })
        });
        wait(&mut ui, "file manager rejected the folder", |_| {
            ToastHub::global().snapshot().iter().any(|t| {
                t.kind == ToastKind::Error
                    && t.message == message
                    && t.title.as_deref() == Some("SFTP")
            })
        });
        assert_eq!(receiver.try_recv().unwrap(), folder);
        std::fs::remove_dir(&folder).unwrap();
        ui.update(|_, cx| {
            shell.update(cx, |s, cx| {
                s.launch_transfer_directory(
                    folder.display().to_string(),
                    |_| panic!("a disappeared folder must not be launched"),
                    cx,
                );
            })
        });
        ui.run_until_parked();
        assert!(!folder.exists());
    }
}
