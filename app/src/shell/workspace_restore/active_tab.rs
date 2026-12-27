use super::*;
use std::time::Duration;

impl NetcattyShell {
    pub(in crate::shell) fn schedule_active_tab_save(&mut self, cx: &mut Context<Self>) {
        if self.is_quitting || self.window_role != ShellWindowRole::Primary {
            return;
        }
        let timer = cx.background_executor().timer(Duration::from_millis(100));
        let target = self.active_tab_id.clone();
        self.workspace_controller.pending_active_tab_save =
            Some(cx.spawn(async move |shell, cx| {
                timer.await;
                let _ = shell.update(cx, |shell, cx| {
                    if shell.is_quitting || shell.active_tab_id != target {
                        return;
                    }
                    let Some(store) = &shell.settings_runtime else {
                        return;
                    };
                    let ids = shell
                        .tabs
                        .iter()
                        .filter(|tab| !shell.catty_opened_sessions.is_silent(&tab.id))
                        .map(|tab| tab.id.as_str());
                    match store.patch_active_tab(&target, ids) {
                        Ok(true) => {}
                        // A missing base or changed membership needs the same live
                        // rebuild and debounce as a pending directory update.
                        Ok(false) => shell.schedule_cwd_persist(cx),
                        Err(error) => {
                            toast_error(error.to_string(), None);
                        }
                    }
                });
            }));
    }
}
