use super::*;
use crate::chrome::overlays::{toast_success, toast_warning};
use crate::runtime::vault_runtime::ExportFormat;
use netcatty_domain::importers::{HostExport, get_vault_csv_template};
use std::io::Write;

fn save_export(path: &std::path::Path, contents: &str) -> Result<(), String> {
    let parent = path.parent().ok_or_else(|| "Missing destination folder".to_owned())?;
    let mut output = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
    output
        .write_all(contents.as_bytes())
        .and_then(|()| output.as_file().sync_all())
        .map_err(|e| e.to_string())?;
    output.persist(path).map_err(|e| e.to_string())?;
    Ok(())
}

impl NetcattyShell {
    pub(super) fn download_vault_csv_template(&self, cx: &mut Context<Self>) {
        let dir = dirs::download_dir().or_else(dirs::home_dir).unwrap_or_default();
        let chooser = cx.prompt_for_new_path(&dir, Some("netcatty-vault-template.csv"));
        cx.spawn(async move |shell, cx| {
            let result: Result<(), String> = async {
                let Some(path) = chooser
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?
                else {
                    return Ok(());
                };
                cx.background_executor()
                    .spawn(async move { save_export(&path, &get_vault_csv_template(true)) })
                    .await
            }
            .await;
            if let Err(error) = result {
                let _ = shell.update(cx, |_, cx| {
                    toast_error(error, None);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    pub(super) fn export_vault_hosts(&self, format: ExportFormat, cx: &mut Context<Self>) {
        let Some(vault) = &self.vault_runtime else {
            return;
        };
        let messages = crate::chrome::i18n::Messages::current(cx);
        // SSH exports contain no secrets. Check route eligibility before opening
        // the picker. CSV and backups only read credentials after confirmation.
        let prepared = if format == ExportFormat::OpenSshConfig {
            match vault.export_hosts_with_stats(format) {
                Ok(report) if report.exported > 0 => Some(report),
                Ok(_) => {
                    toast_warning(messages.text("vault.hosts.export.sshEmpty"), None);
                    return;
                }
                Err(error) => {
                    toast_error(
                        error.to_string(),
                        Some(messages.text("vault.hosts.export.sshFailed").into()),
                    );
                    return;
                }
            }
        } else {
            if vault.payload().hosts.iter().all(|h| {
                format == ExportFormat::Csv
                    && h.protocol
                        .as_ref()
                        .is_some_and(|p| p.is_plugin() || p.as_str() == "serial")
            }) {
                toast_warning(messages.text("vault.hosts.export.toast.noHosts"), None);
                return;
            }
            None
        };
        let filename = match format {
            ExportFormat::OpenSshConfig => "netcatty-ssh.conf".to_owned(),
            ExportFormat::Csv | ExportFormat::NetcattyJson => {
                let ext = if format == ExportFormat::Csv {
                    "csv"
                } else {
                    "json"
                };
                format!(
                    "hosts_export_{}.{ext}",
                    chrono::Utc::now().format("%Y-%m-%d")
                )
            }
        };
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let chooser = cx.prompt_for_new_path(&dir, Some(&filename));
        cx.spawn(async move |shell, cx| {
            let result: Result<Option<HostExport>, String> = async {
                let Some(path) = chooser
                    .await
                    .map_err(|e| e.to_string())?
                    .map_err(|e| e.to_string())?
                else {
                    return Ok(None);
                };
                let mut report = match prepared {
                    Some(report) => report,
                    None => shell
                        .read_with(cx, |s, _| {
                            s.vault_runtime
                                .as_ref()
                                .ok_or_else(|| "Vault unavailable".to_owned())?
                                .export_hosts_with_stats(format)
                                .map_err(|e| e.to_string())
                        })
                        .map_err(|e| e.to_string())??,
                };
                if report.exported == 0 && format == ExportFormat::Csv {
                    return Ok(Some(report));
                }
                let contents = std::mem::take(&mut report.text);
                cx.background_executor()
                    .spawn(async move {
                        save_export(&path, &contents)?;
                        Ok(Some(report))
                    })
                    .await
            }
            .await;
            let _ = shell.update(cx, |_, cx| {
                match result {
                    Err(e) => {
                        toast_error(e, None);
                    }
                    Ok(Some(report)) => show_export_result(format, report, cx),
                    Ok(None) => return,
                }
                cx.notify();
            });
        })
        .detach();
    }
}

fn show_export_result(format: ExportFormat, report: HostExport, cx: &App) {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let warn = |key: &'static str, count: usize| {
        if count > 0 {
            toast_warning(messages.format(key, &[("count", &count.to_string())]), None);
        }
    };
    match format {
        ExportFormat::OpenSshConfig => warn("vault.hosts.export.sshSkipped", report.skipped),
        ExportFormat::Csv => {
            if report.exported == 0 {
                toast_warning(messages.text("vault.hosts.export.toast.noHosts"), None);
                return;
            }
            warn(
                "vault.hosts.export.toast.passphrasesSkipped",
                report.unreadable_passphrases,
            );
            warn(
                "vault.hosts.export.toast.proxyCredentialsSkipped",
                report.unreadable_proxy_credentials,
            );
            let count = report.exported.to_string();
            if report.skipped > 0 {
                toast_warning(
                    messages.format(
                        "vault.hosts.export.toast.successWithSkipped",
                        &[("count", &count), ("skipped", &report.skipped.to_string())],
                    ),
                    None,
                );
            } else {
                toast_success(
                    messages.format("vault.hosts.export.toast.success", &[("count", &count)]),
                    None,
                );
            }
        }
        ExportFormat::NetcattyJson => {}
    }
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn ssh_export_menu_excludes_dangling_proxy_and_dependants_before_save() {
    use crate::shell::ui_test_support::{click, offline_window, wait};
    use gpui_kit::test::TestWindowExt;
    use netcatty_domain::models::{Host, HostChainConfig};

    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            let vault = s.vault_runtime.as_mut().unwrap();
            let mut data = vault.payload().clone();
            data.hosts = vec![
                Host {
                    id: "hop".into(),
                    label: "Hop".into(),
                    hostname: "relay.invalid".into(),
                    proxy_profile_id: Some("missing".into()),
                    ..Default::default()
                },
                Host {
                    id: "behind".into(),
                    label: "Behind".into(),
                    hostname: "behind.invalid".into(),
                    host_chain: Some(HostChainConfig {
                        host_ids: vec!["hop".into()],
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            ];
            vault.replace_payload(data).unwrap();
            s.refresh_named_rows();
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-export-ssh");
    assert!(!app.did_prompt_for_new_path());

    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.vault_runtime.as_mut().unwrap().upsert_host(Host {
                id: "safe".into(),
                label: "Safe".into(),
                hostname: "safe.invalid".into(),
                username: "ops".into(),
                direct_proxy: Some(true),
                ..Default::default()
            }).unwrap();
            s.refresh_named_rows();
            cx.notify();
        });
        w.render_frame(cx);
    });
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-export-ssh");
    assert!(app.did_prompt_for_new_path());
    let path = profile.path().join("export.conf");
    app.simulate_new_path_selection(|_| Some(path.clone()));
    wait(&mut ui, "OpenSSH export", |_| path.is_file());
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "Host Safe\n    HostName safe.invalid\n    User ops\n"
    );
}

#[cfg(all(test, feature = "ui-tests"))]
#[::core::prelude::v1::test]
fn vault_csv_template_save_and_cancel_keep_import_dialog_and_vault_unchanged() {
    use crate::shell::ui_test_support::{click, offline_window, wait};
    use gpui_kit::test::TestWindowExt;

    let profile = tempfile::tempdir().unwrap();
    let (app, shell, mut ui) = offline_window(profile.path());
    app.background_executor.allow_parking();
    ui.update(|w, cx| {
        shell.update(cx, |s, cx| {
            s.select_tab(VAULT_TAB_ID.into(), w, cx);
            cx.notify();
        });
        w.render_frame(cx);
    });
    let before = ui.read(|cx| shell.read(cx).vault_runtime.as_ref().unwrap().payload().hosts.clone());
    click(&mut ui, "vault-new-host-chevron");
    click(&mut ui, "new-host-menu-import");
    let output = tempfile::tempdir().unwrap();
    let path = output.path().join("自选模板.csv");
    for selected in [None, Some(path.clone())] {
        click(&mut ui, "vault-import-csv-template");
        assert!(app.did_prompt_for_new_path());
        app.simulate_new_path_selection(|_| selected.clone());
        ui.run_until_parked();
        if selected.is_none() {
            assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 0);
        } else {
            wait(&mut ui, "CSV template saved", |_| path.is_file());
            assert_eq!(std::fs::read(&path).unwrap(), get_vault_csv_template(true).as_bytes());
            assert_eq!(std::fs::read_dir(output.path()).unwrap().count(), 1);
        }
        ui.read(|cx| {
            let s = shell.read(cx);
            assert_eq!(s.vault_modal, Some(VaultModal::Import));
            assert!(s.vault_import_request.is_none());
            assert_eq!(s.vault_runtime.as_ref().unwrap().payload().hosts, before);
        });
    }
}
