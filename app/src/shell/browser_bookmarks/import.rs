use super::*;
use gpui_kit::{PromptButton, PromptLevel};

#[cfg(all(test, feature = "ui-tests"))]
mod tests;

impl NetcattyShell {
    pub(in crate::shell) fn import_browser_bookmarks_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked || !self.side_panel_state.browser.bookmarks_open {
            return;
        }
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        let store = vault.bookmark_store();
        let target = store.root_dir().to_owned();
        let labels = Messages::current(cx);
        let zh = labels.locale().starts_with("zh");
        let choose = choose_bookmark_file(window, cx);
        cx.spawn_in(window, async move |shell, cx| {
            let Some(path) = choose.await else {
                return;
            };
            let active = |s: &NetcattyShell| !s.app_locked && s.side_panel_state.browser.bookmarks_open
                && s.vault_runtime.as_ref().is_some_and(|v| v.root_dir() == target);
            if !shell.update_in(cx, |s, _, _| active(s)).unwrap_or(false) { return; }
            let preview = cx
                .background_executor()
                .spawn(async move { store.preview_browser_bookmarks_from_file(&path) })
                .await;
            let Ok(Some((answer, plan))) = shell.update_in(cx, |s, w, cx| {
                if !active(s) {
                    return None;
                }
                let plan = match preview {
                    Ok(p) => p,
                    Err(e) => {
                        toast_error(e.to_string(), None);
                        return None;
                    }
                };
                if !plan.file_unchanged() {
                    source_unavailable(zh);
                    return None;
                }
                let detail = summary(&plan, zh);
                if plan.additions().is_empty() {
                    toast_info(detail, None);
                    return None;
                }
                // AppKit gives Return to the first button and GPUI initially
                // focuses the last non-cancel button. Both must be read-only.
                let answer = w.prompt(
                    PromptLevel::Warning,
                    if zh {
                        "导入书签？"
                    } else {
                        "Import bookmarks?"
                    },
                    Some(&detail),
                    &[
                        PromptButton::cancel(labels.text("common.cancel")),
                        PromptButton::ok(if zh { "追加书签" } else { "Add bookmarks" }),
                        PromptButton::new(if zh { "查看详情" } else { "View details" }),
                    ],
                    cx,
                );
                Some((answer, plan))
            }) else {
                return;
            };
            match answer.await {
                Ok(1) => {}
                Ok(2) => {
                    let _ = shell.update_in(cx, |s, w, cx| {
                        if !active(s) {
                            return;
                        }
                        if !plan.file_unchanged() {
                            source_unavailable(zh);
                            return;
                        }
                        let _answer = w.prompt(
                            PromptLevel::Info,
                            if zh { "导入规则" } else { "How importing works" },
                            // Native sheets can outlive the unlocked vault view.
                            Some(if zh {
                                "跳过重复、无效或缺少对应主机的书签。关闭此说明不会导入书签。"
                            } else {
                                "Duplicates, invalid entries and bookmarks with missing hosts are skipped. Closing this explanation imports nothing."
                            }),
                            &[PromptButton::cancel(if zh { "关闭" } else { "Close" })],
                            cx,
                        );
                    });
                    return;
                }
                _ => return,
            }
            let _ = shell.update_in(cx, |s, w, cx| {
                if !active(s) {
                    return;
                }
                let Some(vault) = s.vault_runtime.as_mut() else {
                    return;
                };
                match vault.import_bookmarks(plan) {
                    Ok(()) => {
                        s.project_browser_bookmarks(w, cx);
                        cx.notify();
                        crate::chrome::overlays::toast_success(
                            if zh {
                                "已追加书签"
                            } else {
                                "Bookmarks added"
                            },
                            None,
                        );
                    }
                    Err(e) => {
                        toast_error(e.to_string(), None);
                    }
                }
            });
        })
        .detach();
    }
}

fn choose_bookmark_file(
    window: &Window,
    cx: &mut App,
) -> futures::future::LocalBoxFuture<'static, Option<PathBuf>> {
    use futures::FutureExt as _;
    if cx.is_test() {
        let picker = cx.prompt_for_paths(gpui_kit::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Select bookmark JSON".into()),
        });
        return async move { picker.await.ok()?.ok()??.into_iter().next() }.boxed_local();
    }
    let dialog = rfd::AsyncFileDialog::new()
        .set_parent(window)
        .set_title("Select bookmark JSON")
        .add_filter("Bookmark JSON", &["json"]);
    async move { dialog.pick_file().await.map(|f| f.path().to_owned()) }.boxed_local()
}

fn source_unavailable(zh: bool) {
    toast_error(
        if zh {
            "所选书签文件已变化或无法读取。"
        } else {
            "The selected bookmark file changed or cannot be read."
        }
        .to_owned(),
        None,
    );
}

fn summary(plan: &netcatty_domain::storage::BookmarkImport, zh: bool) -> String {
    let count = plan.additions().len();
    let skipped = plan.skipped;
    let missing = plan.missing_hosts;
    let mut detail = if zh {
        format!("可追加 {count} 条，重复或无效 {skipped} 条，缺少主机 {missing} 条。")
    } else {
        format!("{count} to add, {skipped} duplicate or invalid, {missing} missing a host.")
    };
    if count == 0 {
        return detail;
    }
    detail.push_str(if zh {
        "只追加所选文件中的新书签，不会覆盖已有书签或修改源文件。"
    } else {
        " Only new bookmarks from the selected file will be added. Existing bookmarks and the source file stay unchanged."
    });
    detail
}
