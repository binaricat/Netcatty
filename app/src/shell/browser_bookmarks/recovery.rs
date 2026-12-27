use super::*;
use gpui_kit::{PromptButton, PromptLevel};

#[cfg(all(target_os = "macos", test, feature = "ui-tests"))]
mod tests;
#[cfg(all(windows, test, feature = "ui-tests"))]
mod windows_tests;

impl NetcattyShell {
    pub(in crate::shell) fn review_browser_bookmarks(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.start_bookmark_recovery(window, cx, None);
    }

    pub(in crate::shell) fn import_browser_bookmarks_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.app_locked {
            return;
        }
        let choose = choose_bookmark_file(window, cx);
        cx.spawn_in(window, async move |shell, cx| {
            let Some(path) = choose.await else {
                return;
            };
            let _ = shell.update_in(cx, |s, w, cx| {
                s.start_bookmark_recovery(w, cx, Some(path));
            });
        })
        .detach();
    }

    fn start_bookmark_recovery(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        file: Option<PathBuf>,
    ) {
        if self.app_locked {
            return;
        }
        let Some(vault) = self.vault_runtime.as_ref() else {
            return;
        };
        let store = vault.bookmark_store();
        let target = store.vault_file_path();
        let labels = Messages::current(cx);
        let zh = labels.locale().starts_with("zh");
        cx.spawn_in(window, async move |shell, cx| {
            let preview = cx
                .background_executor()
                .spawn(async move {
                    match file {
                        Some(path) => store.preview_browser_bookmarks_from_file(&path),
                        None => store.preview_browser_bookmarks(),
                    }
                })
                .await;
            let Ok(Some((answer, plan))) = shell.update_in(cx, |s, w, cx| {
                if s.app_locked
                    || !s.side_panel_state.browser.bookmarks_open
                    || s.vault_runtime.as_ref()?.bookmark_store().vault_file_path() != target
                {
                    return None;
                }
                let plan = match preview {
                    Ok(p) => p,
                    Err(e) => {
                        toast_error(e.to_string(), None);
                        return None;
                    }
                };
                if !plan.source_unlocked() {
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
                        "找回书签？"
                    } else {
                        "Recover bookmarks?"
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
                        if s.app_locked || !s.side_panel_state.browser.bookmarks_open {
                            return;
                        }
                        if !plan.source_unlocked() {
                            source_unavailable(zh);
                            return;
                        }
                        let _answer = w.prompt(
                            PromptLevel::Info,
                            if zh { "复制规则" } else { "How copying works" },
                            // Native sheets can outlive the unlocked vault view.
                            Some(if zh {
                                "跳过重复、无效或缺少对应主机的书签。关闭此说明不会复制书签。确认追加后，可在当前库的书签列表中查看标题和地址。"
                            } else {
                                "Duplicates, invalid entries and bookmarks with missing hosts are skipped. Closing this explanation copies nothing. After adding bookmarks, view titles and addresses in this vault’s bookmark list."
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
                if s.app_locked || !s.side_panel_state.browser.bookmarks_open {
                    return;
                }
                let Some(vault) = s.vault_runtime.as_mut() else {
                    return;
                };
                match vault.recover_bookmarks(plan) {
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
    toast_error(if zh {
        "无法验证书签来源。应用锁已启用、锁记录缺失或无效，或来源已变化。"
    } else {
        "Cannot verify the bookmark source. It changed, App Lock is on, or the lock record is missing or invalid."
    }.to_owned(), None);
}

fn summary(plan: &netcatty_domain::storage::BookmarkRecovery, zh: bool) -> String {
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
        "将全部可用书签复制到当前资料库，可能包含曾删除的书签。不会覆盖已有书签或修改源文件。来源资料重新加锁无法保护这些副本，请在当前资料库单独启用应用锁。"
    } else {
        " Copy all eligible bookmarks to this vault, including any previously deleted ones. Existing bookmarks and the source file stay unchanged. Locking the source again won't protect these copies. Enable App Lock separately in this vault."
    });
    detail
}
