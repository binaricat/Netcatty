//! A file is shared with exactly the importer selected in the host dialog.
//! The preview belongs to this dialog instance. Closing it cancels file reads
//! and drops both the original drafts and their display-only projection.
use super::*;
use crate::chrome::{i18n::Messages, vault::import_dialog::PluginImportUi};
use crate::runtime::plugin_host_views as views;
use netcatty_transport::plugin_host::{DefaultPluginHostService, HostImporter};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct Session {
    pub(super) ui: PluginImportUi,
    task: Option<Task<()>>,
    stop: CancellationToken,
    group: Option<String>,
    records: Vec<Value>,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.cancel()
    }
}

impl Session {
    fn fail(&mut self, message: String) {
        self.records = Vec::new();
        self.ui.selected = None;
        self.ui.preview = None;
        self.ui.progress = None;
        self.ui.error = Some(message);
    }
}

impl NetcattyShell {
    fn importer_host(&self, cx: &App) -> Option<Arc<DefaultPluginHostService>> {
        if self.app_locked
            || self.window_role != ShellWindowRole::Primary
            || self.vault_modal != Some(VaultModal::Import)
            || self.vault_runtime.is_none()
            || self.vault_import_request.is_some()
        {
            return None;
        }
        let dir = self.settings_runtime.as_ref()?.root_dir();
        let service = views::controller(Some(dir), cx)?.plugin_host_service();
        views::command_service(cx).filter(|live| Arc::ptr_eq(live, &service))
    }

    pub(super) fn load_plugin_importers(&mut self, cx: &mut Context<Self>) {
        self.plugin_import = None;
        let Some(host) = self.importer_host(cx) else {
            return;
        };
        let locale = Messages::current(cx).locale();
        let pending = TokioRuntime::handle(cx).spawn_blocking(move || host.importers(locale));
        let mut state = Box::<Session>::default();
        let stop = state.stop.clone();
        state.task = Some(cx.spawn(async move |shell, cx| {
            let loaded = pending.await;
            let _ = shell.update(cx, |s, cx| {
                if stop.is_cancelled() || s.importer_host(cx).is_none() {
                    return;
                }
                let Some(dialog) = s.plugin_import.as_mut() else {
                    return;
                };
                match loaded {
                    Ok(Ok(importers)) if importers.is_empty() => {
                        s.plugin_import = None;
                        return;
                    }
                    Ok(Ok(importers)) => dialog.ui.importers = importers,
                    _ => dialog.fail(
                        Messages::current(cx)
                            .text("plugins.interaction.failed")
                            .into(),
                    ),
                }
                cx.notify();
            });
        }));
        self.plugin_import = Some(state);
    }

    pub(super) fn pick_plugin_import(&mut self, importer: HostImporter, cx: &mut Context<Self>) {
        let Some(host) = self.importer_host(cx) else {
            return;
        };
        if !self.import_destination.valid(&self.groups, cx)
            || self.vault_import_step != Default::default()
        {
            return;
        }
        let Some(dialog) = self.plugin_import.as_mut() else {
            return;
        };
        if dialog.ui.selected.is_some() || !dialog.ui.importers.contains(&importer) {
            return;
        }
        let Some(revoked) = host.importer_invalidation(&importer) else {
            dialog.fail(
                Messages::current(cx)
                    .text("plugins.interaction.failed")
                    .into(),
            );
            dialog.ui.importers.retain(|p| p != &importer);
            return;
        };
        let chooser = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(format!("{} · {}", importer.title, importer.plugin_name).into()),
        });
        let runtime = TokioRuntime::handle(cx);
        dialog.group = self.import_destination.selected(cx);
        dialog.ui.error = None;
        dialog.ui.selected = Some(importer.clone());
        dialog.stop.cancel();
        dialog.stop = CancellationToken::new();
        let stop = dialog.stop.clone();
        dialog.task = Some(cx.spawn(async move |shell, cx| {
            let result = match futures::future::select(chooser, Box::pin(revoked.cancelled())).await
            {
                futures::future::Either::Left((result, _)) => result,
                futures::future::Either::Right(_) => {
                    if !stop.is_cancelled() {
                        let _ = shell.update(cx, |s, cx| s.revoke_plugin_import(&importer, cx));
                    }
                    return;
                }
            };
            if stop.is_cancelled() {
                return;
            }
            let path = match result {
                Ok(Ok(Some(mut paths))) if paths.len() == 1 => paths.remove(0),
                result => {
                    let _ = shell.update(cx, |s, cx| {
                        if let Some(dialog) = s.plugin_import.as_mut() {
                            dialog.ui.selected = None;
                            if !matches!(result, Ok(Ok(None))) {
                                dialog.fail(
                                    Messages::current(cx)
                                        .text("vault.import.plugins.fileUnavailable")
                                        .into(),
                                );
                            }
                            cx.notify();
                        }
                    });
                    return;
                }
            };
            let still_allowed = shell
                .update(cx, |s, cx| {
                    s.importer_host(cx)
                        .is_some_and(|live| Arc::ptr_eq(&live, &host))
                })
                .unwrap_or(false);
            if !still_allowed || revoked.is_cancelled() || !host.importer_current(&importer) {
                let _ = shell.update(cx, |s, cx| s.revoke_plugin_import(&importer, cx));
                return;
            }
            let (send, updates) = async_channel::bounded::<Value>(1);
            let progress = Arc::new(move |msg| {
                let _ = send.force_send(msg);
            });
            let worker = host.clone();
            let provider = importer.clone();
            let token = stop.clone();
            let mut pending = runtime
                .spawn(async move { worker.preview_import(provider, path, token, progress).await });
            let result = loop {
                use futures::future::{select, Either};
                match select(&mut pending, Box::pin(updates.recv())).await {
                    Either::Left((result, _)) => break result,
                    Either::Right((Err(_), _)) => break pending.await,
                    Either::Right((Ok(event), _)) => {
                        if stop.is_cancelled() {
                            return;
                        }
                        let _ = shell.update(cx, |s, cx| {
                            if let Some(dialog) = s.plugin_import.as_mut() {
                                let completed =
                                    event["completed"].as_u64().unwrap_or_default().to_string();
                                let total = event["total"]
                                    .as_u64()
                                    .map(|n| n.to_string())
                                    .unwrap_or_else(|| "?".into());
                                let message = event["message"].as_str().unwrap_or_default();
                                dialog.ui.progress = Some(Messages::current(cx).format(
                                    "vault.import.plugins.progress",
                                    &[
                                        ("completed", &completed),
                                        ("total", &total),
                                        ("message", message),
                                    ],
                                ));
                                cx.notify();
                            }
                        });
                    }
                }
            };
            if stop.is_cancelled() {
                return;
            }
            let ready = shell.update(cx, |s, cx| {
                if revoked.is_cancelled()
                    || !s
                        .importer_host(cx)
                        .is_some_and(|live| Arc::ptr_eq(&live, &host))
                    || !host.importer_current(&importer)
                {
                    s.revoke_plugin_import(&importer, cx);
                    return false;
                }
                let Some(dialog) = s.plugin_import.as_mut() else {
                    return false;
                };
                let m = Messages::current(cx);
                cx.notify();
                let mut records = match result {
                    Ok(Ok(records)) => records,
                    Ok(Err(error)) => {
                        dialog.fail(error.server_message());
                        return false;
                    }
                    Err(_) => {
                        dialog.fail(m.text("plugins.interaction.failed").into());
                        return false;
                    }
                };
                let Some(vault) = s.vault_runtime.as_ref() else {
                    return false;
                };
                match vault.preview_plugin_import(&records, dialog.group.as_deref()) {
                    Ok(preview) => {
                        let count = |kind: &str| {
                            records
                                .iter()
                                .filter(|r| r["type"] == kind)
                                .count()
                                .to_string()
                        };
                        dialog.ui.summary = m.format(
                            "vault.import.plugins.summary",
                            &[
                                ("parsed", &count("draft")),
                                ("warnings", &count("warning")),
                                ("errors", &count("error")),
                            ],
                        );
                        dialog.ui.preview = Some(preview);
                        dialog.ui.progress = None;
                        // The host validates the complete stream above. No original
                        // credentials are needed for a rejected preview. Only valid
                        // drafts can participate in a future user-confirmed write.
                        if dialog.ui.can_commit() {
                            records.retain(|r| r["type"] == "draft");
                            dialog.records = records;
                        }
                        true
                    }
                    Err(error) => {
                        dialog.fail(error);
                        false
                    }
                }
            });
            drop(updates);
            // A ready preview can remain open while permissions change in another window.
            if matches!(ready, Ok(true)) {
                drop(host);
                revoked.cancelled().await;
                if !stop.is_cancelled() {
                    let _ = shell.update(cx, |s, cx| s.revoke_plugin_import(&importer, cx));
                }
            }
        }));
    }

    fn revoke_plugin_import(&mut self, importer: &HostImporter, cx: &mut Context<Self>) {
        if let Some(dialog) = self.plugin_import.as_mut() {
            dialog.fail(
                Messages::current(cx)
                    .text("plugins.interaction.failed")
                    .into(),
            );
            dialog.ui.importers.retain(|p| p != importer);
            cx.notify();
        }
    }

    pub(super) fn commit_plugin_import(&mut self, cx: &mut Context<Self>) {
        let Some(host) = self.importer_host(cx) else {
            return;
        };
        let Some(dialog) = self.plugin_import.as_mut() else {
            return;
        };
        if !dialog.ui.can_commit() {
            return;
        }
        let Some(provider) = dialog.ui.selected.as_ref() else {
            return;
        };
        let m = Messages::current(cx);
        if !host.importer_current(provider)
            || !self.import_destination.valid(&self.groups, cx)
            || self.import_destination.selected(cx) != dialog.group
        {
            dialog.fail(m.text("plugins.interaction.failed").into());
            return;
        }
        let Some(vault) = self.vault_runtime.as_mut() else {
            return;
        };
        match vault.commit_plugin_import(&dialog.records, dialog.group.as_deref()) {
            Ok(counts) => {
                self.plugin_import = None;
                self.vault_modal = None;
                let rows = vault.to_ui_subpages();
                self.vault_subpages.keychain.replace_key_rows(rows.keychain);
                let snippets = &mut self.vault_subpages.snippets;
                snippets.items = rows.snippets.items;
                snippets.packages = rows.snippets.packages;
                snippets.item_options = rows.snippets.item_options;
                Self::refresh_compose_snippets(snippets, cx);
                self.refresh_named_rows();
                self.refresh_forward_hosts();
                crate::chrome::overlays::toast_success(
                    m.format(
                        "vault.import.plugins.committed",
                        &[("count", &counts.added.to_string())],
                    ),
                    None,
                );
            }
            Err(error) => dialog.ui.error = Some(error),
        }
    }
}
#[cfg(all(test, feature = "ui-tests"))]
mod tests;
