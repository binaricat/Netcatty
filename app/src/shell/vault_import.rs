use super::*;
use crate::chrome::vault::import_dialog::{FileChoice, ImportProgress, ImportStage};
use crate::runtime::vault_runtime::{
    ManagedSelection, ImportCommitError, accumulate_parsed, finalize_parsed_import, parse_single_import_source,
};
use netcatty_domain::importers::{ImportFormat, VaultImportResult};

fn read_text(bytes: &[u8], format: ImportFormat, choice: FileChoice) -> String {
    use encoding_rs::{GB18030, UTF_8};
    if format == ImportFormat::RdpFile && matches!(choice, FileChoice::Auto) {
        return netcatty_domain::remote_desktop::decode_rdp_file_bytes(bytes);
    }
    let (encoding, offset) = match choice {
        FileChoice::Utf8 => (UTF_8, 0),
        FileChoice::Gb18030 => (GB18030, 0),
        _ => encoding_rs::Encoding::for_bom(bytes).unwrap_or_else(|| {
            let fallback = matches!(format, ImportFormat::Csv | ImportFormat::MobaxtermIni)
                && std::str::from_utf8(bytes).is_err();
            (if fallback { GB18030 } else { UTF_8 }, 0)
        }),
    };
    encoding
        .decode_with_bom_removal(&bytes[offset..])
        .0
        .into_owned()
}

struct ImportFile {
    path: PathBuf,
    group: Option<String>,
    selection_error: Option<String>,
}

// Electron receives webkitRelativePath including the selected directory itself.
fn source_group(root: &std::path::Path, path: &std::path::Path, format: ImportFormat) -> Option<String> {
    let mut parts = path.parent()?.strip_prefix(root).ok()?.iter()
        .map(|part| part.to_string_lossy().into_owned()).collect::<Vec<_>>();
    let selected = file_name(root);
    match format {
        ImportFormat::SecureCrt => {
            if !selected.eq_ignore_ascii_case("sessions")
                && parts.first().is_some_and(|p| p.eq_ignore_ascii_case("sessions"))
            {
                parts.remove(0);
            }
        }
        ImportFormat::FinalShell => {
            if !selected.eq_ignore_ascii_case("conn") && !selected.is_empty() {
                parts.insert(0, selected);
            }
        }
        _ => return None,
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

fn import_paths(paths: Vec<PathBuf>, format: ImportFormat) -> Result<Vec<ImportFile>, String> {
    let multiple = paths.len() > 1;
    let mut files = Vec::new();
    let mut pending = paths
        .into_iter()
        .rev()
        .map(|p| (p, None::<PathBuf>))
        .collect::<Vec<_>>();
    let mut directories = std::collections::HashSet::new();
    while let Some((path, root)) = pending.pop() {
        let metadata = if root.is_none() {
            std::fs::metadata(&path)
        } else {
            std::fs::symlink_metadata(&path)
        };
        // A selected file can disappear before enumeration. Keep its error in
        // source order and let finish_file apply the single vs batch policy.
        let (directory, selection_error) = match metadata {
            Ok(meta) if meta.is_dir() => (true, None),
            Ok(meta) if meta.is_file() => (false, None),
            Ok(_) => continue, // Never follow nested links or open special files.
            Err(error) if matches!(format, ImportFormat::RdpFile |
                ImportFormat::SecureCrt | ImportFormat::FinalShell) =>
                (false, Some(error.to_string())),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        if directory {
            let canonical = std::fs::canonicalize(&path).map_err(|e| e.to_string())?;
            if !directories.insert(canonical) {
                continue;
            }
            let mut children = std::fs::read_dir(&path)
                .map_err(|e| e.to_string())?
                .map(|entry| entry.map(|v| v.path()))
                .collect::<Result<Vec<_>, _>>()
                .map_err(|e| e.to_string())?;
            children.sort();
            let root = root.unwrap_or(path);
            pending.extend(children.into_iter().rev().map(|p| (p, Some(root.clone()))));
        } else {
            let name = file_name(&path).to_ascii_lowercase();
            let accepted = match format {
                ImportFormat::SecureCrt => name.ends_with(".ini")
                    && !matches!(name.as_str(), "default.ini" | "__folderdata__.ini"),
                ImportFormat::FinalShell => name.ends_with(".json"),
                ImportFormat::RdpFile => !multiple || name.ends_with(".rdp"),
                _ => true,
            };
            if accepted {
                let group = root.as_deref().and_then(|root| source_group(root, &path, format));
                files.push(ImportFile { path, group, selection_error });
            }
        }
    }
    if files.is_empty() {
        return Err("The selection contains no matching files.".into());
    }
    Ok(files)
}

fn finish_file(
    parsed: Result<VaultImportResult, String>,
    format: ImportFormat,
    name: &str,
    folder: Option<String>,
    allow_partial: bool,
) -> Result<VaultImportResult, String> {
    let mut parsed = match parsed {
        Ok(parsed) => parsed,
        Err(error) if allow_partial => {
            let mut skipped = VaultImportResult::default();
            skipped.stats.skipped = 1;
            skipped.warnings.push(format!("{name}: {error}"));
            skipped
        }
        Err(error) => return Err(format!("{name}: {error}")),
    };
    if let Some(group) = folder {
        for host in &mut parsed.hosts {
            if host.group.as_deref().is_none_or(str::is_empty) {
                host.group = Some(group.clone());
            }
        }
    }
    if parsed.hosts.is_empty() && parsed.stats.skipped == 0 && parsed.warnings.is_empty() {
        let kind = match format {
            ImportFormat::SecureCrt => "SecureCRT session",
            ImportFormat::FinalShell => "FinalShell connection",
            ImportFormat::RdpFile => "RDP connection",
            _ => "connection",
        };
        parsed.stats.skipped = 1;
        parsed.warnings.push(format!("{name}: no importable {kind} found."));
    }
    Ok(parsed)
}

/// Electron `application/state/useVaultImportHandlers.ts:127-141`.
fn import_format_label(format: ImportFormat) -> &'static str {
    match format {
        ImportFormat::PuttyReg => "PuTTY",
        ImportFormat::MobaxtermIni => "MobaXterm",
        ImportFormat::Csv => "CSV",
        ImportFormat::SecureCrt => "SecureCRT",
        ImportFormat::FinalShell => "FinalShell",
        ImportFormat::RdpFile => "RDP",
        ImportFormat::OpenSshConfig => "ssh_config",
        // Electron's import handler has no Netcatty JSON format; the vault dialog does not offer it.
        ImportFormat::NetcattyJson => "Netcatty JSON",
    }
}

/// Electron `application/state/useVaultImportHandlers.ts:595-670`: the completion toast of a
/// vault import. `count` is the number of hosts written (plus the hosts converted to managed),
/// `skipped` comes from the importer and `duplicates` adds the hosts that already existed in the
/// vault to the in-source duplicates (`countVaultImportDuplicates`, managed imports excepted).
fn notify_import_completed(
    format: ImportFormat,
    managed: bool,
    result: &VaultImportResult,
    cx: &App,
) -> ImportStage {
    let messages = crate::chrome::i18n::Messages::current(cx);
    let format_label = import_format_label(format);
    let total_affected = result.hosts.len();
    let skipped = result.stats.skipped;
    let duplicates = result.stats.duplicates
        + if managed {
            0
        } else {
            result.stats.imported.saturating_sub(total_affected)
        };
    let has_warnings = skipped > 0 || duplicates > 0 || !result.warnings.is_empty();
    let completed_title = Some(
        messages
            .text("vault.import.toast.completedTitle")
            .to_owned(),
    );

    let complete = ImportStage::Complete {
        imported: total_affected,
        skipped,
        duplicates,
    };

    if total_affected == 0 {
        crate::chrome::overlays::toast_warning(
            messages.format("vault.import.toast.noNewHosts", &[("format", format_label)]),
            completed_title,
        );
        return complete;
    }

    if managed {
        crate::chrome::overlays::toast_success(
            messages.format(
                "vault.import.sshConfig.managedSuccess",
                &[("count", &total_affected.to_string())],
            ),
            completed_title,
        );
        return complete;
    }

    let details = messages.format(
        "vault.import.toast.summary",
        &[
            ("count", &total_affected.to_string()),
            ("skipped", &skipped.to_string()),
            ("duplicates", &duplicates.to_string()),
        ],
    );
    if has_warnings {
        let message = match result.warnings.first() {
            Some(first) => format!(
                "{details} {}",
                messages.format("vault.import.toast.firstIssue", &[("issue", first)])
            ),
            None => details,
        };
        crate::chrome::overlays::toast_warning(message, completed_title);
    } else {
        crate::chrome::overlays::toast_success(details, completed_title);
    }
    complete
}

impl NetcattyShell {
    pub(super) fn import_vault_hosts(
        &mut self,
        format: ImportFormat,
        choice: FileChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.vault_import_request.is_some() || self.vault_modal != Some(VaultModal::Import) {
            return;
        }
        if !self.import_destination.valid(&self.groups, cx) {
            self.vault_import_step = crate::chrome::vault::import_dialog::ImportStep::Destination;
            cx.notify();
            return;
        }
        self.plugin_import = None;
        let group = self.import_destination.selected(cx);
        let chooser = cx.prompt_for_paths(PathPromptOptions {
            files: !matches!(choice, FileChoice::Folder),
            directories: matches!(choice, FileChoice::Folder),
            multiple: matches!(format, ImportFormat::RdpFile)
                || matches!(choice, FileChoice::Folder),
            prompt: Some(
                crate::chrome::i18n::Messages::current(cx)
                    .text("vault.hosts.import")
                    .into(),
            ),
        });
        let password = matches!(format, ImportFormat::MobaxtermIni)
            .then(|| {
                self.import_destination
                    .moba_password
                    .read(cx)
                    .value()
                    .to_string()
            })
            .filter(|s| !s.is_empty());
        self.vault_import_request = Some(cx.spawn_in(window, async move |shell, cx| {
            let paths = match chooser
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))
            {
                Ok(Some(paths)) if !paths.is_empty() => paths,
                other => {
                    let _ = shell.update(cx, |s, cx| {
                        s.vault_import_request = None;
                        s.load_plugin_importers(cx);
                        if let Err(error) = other {
                            toast_error(error, None);
                        }
                        cx.notify();
                    });
                    return;
                }
            };
            let managed = matches!(choice, FileChoice::Managed);
            let Ok(root) = shell.update(cx, |s, cx| {
                s.vault_modal = None;
                s.vault_import_progress = Some(ImportProgress {
                    stage: ImportStage::Reading,
                    percent: 5,
                    format: import_format_label(format),
                    selection: file_name(&paths[0]),
                    current: String::new(),
                    total: paths.len(),
                    completed: 0,
                });
                cx.notify();
                s.vault_runtime.as_ref().map(|v| v.root_dir().to_owned())
            }) else {
                return;
            };
            let outcome = async {
                let root = root.ok_or("Vault unavailable")?;
                if managed && (format != ImportFormat::OpenSshConfig || paths.len() != 1) {
                    return Err("Select one SSH config file".to_owned());
                }
                let (files, mut seen) = cx
                    .background_executor()
                    .spawn(async move {
                        use netcatty_domain::{FileVaultStore, VaultStore};
                        let files = import_paths(paths, format)?;
                        let known = if format == ImportFormat::Csv {
                            FileVaultStore::with_dir(root)
                                .load_snapshot()
                                .map_err(|e| e.to_string())?
                                .payload
                                .hosts
                        } else {
                            Vec::new()
                        };
                        Ok::<_, String>((files, known))
                    })
                    .await?;
                update_progress(&shell, cx, |p| {
                    p.total = files.len();
                    if files.len() == 1 {
                        p.selection = file_name(&files[0].path);
                    }
                    p.percent = 10;
                })?;
                let mut result = VaultImportResult::default();
                let mut managed_source = None;
                let allow_partial = files.len() > 1 && matches!(format,
                    ImportFormat::SecureCrt | ImportFormat::FinalShell | ImportFormat::RdpFile);
                for ImportFile { path, group: folder, selection_error } in files {
                    let name = file_name(&path);
                    let master = password.clone();
                    let (parsed, source, known) = cx
                        .background_executor()
                        .spawn(async move {
                            let selection = managed.then(|| ManagedSelection::read(&path))
                                .transpose().map_err(|e| e.to_string())?;
                            let text = if let Some(error) = selection_error {
                                Err(error)
                            } else if let Some(selected) = &selection {
                                Ok(selected.text())
                            } else {
                                std::fs::read(&path)
                                    .map(|bytes| read_text(&bytes, format, choice))
                                    .map_err(|e| e.to_string())
                            };
                            let parsed = text.and_then(|text| {
                                parse_single_import_source(&seen, format, Some(&name), &text, master.as_deref())
                                    .map_err(|e| e.to_string())
                            });
                            let parsed = finish_file(parsed, format, &name, folder, allow_partial)?;
                            Ok::<_, String>((parsed, (path, selection), seen))
                        })
                        .await?;
                    seen = known;
                    if format == ImportFormat::Csv {
                        seen.extend(parsed.hosts.iter().cloned());
                    }
                    accumulate_parsed(&mut result, parsed);
                    update_progress(&shell, cx, |p| {
                        p.stage = ImportStage::Parsing;
                        p.completed += 1;
                        p.current = file_name(&source.0);
                        p.percent = 10 + (p.completed * 50 + p.total / 2) / p.total;
                    })?;
                    if managed {
                        managed_source = source.1;
                    }
                }
                let (parsed, group) = cx
                    .background_executor()
                    .spawn(async move {
                        let parsed = if managed {
                            result
                        } else {
                            let parsed = result.stats.parsed;
                            let mut batch = finalize_parsed_import(result, format, group.as_deref());
                            // A skipped unreadable file is not a parsed session.
                            batch.stats.parsed = parsed;
                            if matches!(format, ImportFormat::SecureCrt | ImportFormat::FinalShell) {
                                let mut seen = std::collections::HashSet::new();
                                batch.groups = batch.hosts.iter().filter_map(|host| host.group.clone())
                                    .filter(|group| !group.is_empty() && seen.insert(group.clone())).collect();
                            }
                            batch
                        };
                        (parsed, group)
                    })
                    .await;
                for (stage, percent) in [(ImportStage::Preparing, 70), (ImportStage::Saving, 85)] {
                    update_progress(&shell, cx, |p| {
                        p.stage = stage;
                        p.percent = percent;
                    })?;
                    let (send, paint) = futures::channel::oneshot::channel();
                    cx.on_next_frame(move |_, _| {
                        let _ = send.send(());
                    });
                    let timeout = cx
                        .background_executor()
                        .timer(std::time::Duration::from_millis(100));
                    futures::future::select(paint, timeout).await;
                }
                shell
                    .update(cx, |s, cx| {
                        let m = crate::chrome::i18n::Messages::current(cx);
                        let vault = s.vault_runtime.as_mut().ok_or("Vault unavailable")?;
                        if parsed.stats.parsed == 0 && parsed.hosts.is_empty() {
                            return Err(m.format(
                                "vault.import.toast.noEntries",
                                &[("format", import_format_label(format))],
                            ));
                        }
                        let result = if let Some(selection) = managed_source {
                            let (result, restored) = vault
                                .commit_managed_ssh(selection, group.as_deref(), parsed)
                                .map_err(|e| e.to_string())?;
                            if let Some(group) = restored {
                                crate::chrome::overlays::toast_success(
                                    format!("{} · {group}", m.text("vault.import.sshConfig.managed")),
                                    Some(m.text("vault.import.toast.completedTitle").to_owned()),
                                );
                                s.refresh_named_rows();
                                return Ok(ImportStage::Complete { imported: 0, skipped: 0, duplicates: 0 });
                            }
                            result
                        } else {
                            vault
                                .commit_import_result(format, parsed)
                                .map_err(|e| match e {
                                    ImportCommitError::Failed(netcatty_domain::DomainError::Storage(_)) => {
                                        m.text("vault.import.progress.persistFailed").to_owned()
                                    }
                                    ImportCommitError::Failed(error) => error.to_string(),
                                    ImportCommitError::RollbackFailed(_) => format!(
                                        "{} {}",
                                        m.text("vault.import.progress.persistFailed"),
                                        m.text("vault.import.progress.rollbackFailed")
                                    ),
                                })?
                        };
                        s.refresh_named_rows();
                        Ok(notify_import_completed(format, managed, &result, cx))
                    })
                    .map_err(|e| e.to_string())?
            }
            .await;
            let _ = shell.update(cx, |s, cx| {
                s.vault_import_request = None;
                if let Some(p) = &mut s.vault_import_progress {
                    match outcome {
                        Ok(stage) => {
                            p.stage = stage;
                            p.percent = 100;
                        }
                        Err(message) => {
                            let title = crate::chrome::i18n::Messages::current(cx)
                                .text("vault.import.toast.failedTitle");
                            toast_error(message.clone(), Some(title.to_owned()));
                            p.stage = ImportStage::Failed(message);
                        }
                    }
                }
                cx.notify();
            });
        }));
    }
}

fn file_name(path: &std::path::Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn update_progress(
    shell: &WeakEntity<NetcattyShell>,
    cx: &mut AsyncWindowContext,
    update: impl FnOnce(&mut ImportProgress),
) -> Result<(), String> {
    shell
        .update(cx, |s, cx| {
            if let Some(p) = &mut s.vault_import_progress {
                update(p);
                cx.notify();
            }
        })
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn folder_import_uses_the_original_picker_root_rules() {
        use std::path::Path;
        for (format, root, file, expected) in [
            (ImportFormat::SecureCrt, "Sessions", "Sessions/Nested.ini", Some("Sessions")),
            (ImportFormat::SecureCrt, "config", "SESSIONS/Web/A.ini", Some("Web")),
            (ImportFormat::SecureCrt, "config", "A.ini", None),
            (ImportFormat::FinalShell, "CONN", "Prod/Web/a.json", Some("Prod/Web")),
            (ImportFormat::FinalShell, "conn", "a.json", None),
            (ImportFormat::FinalShell, "Prod", "Web/a.json", Some("Prod/Web")),
        ] {
            let root = Path::new(root);
            assert_eq!(source_group(root, &root.join(file), format).as_deref(), expected);
        }
    }

    #[::core::prelude::v1::test]
    fn file_encodings_follow_the_original_import_dialog() {
        let word = "日班";
        let (gb, _, errors) = encoding_rs::GB18030.encode(word);
        assert!(!errors);
        assert_eq!(read_text(&gb, ImportFormat::Csv, FileChoice::Auto), word);
        assert_eq!(
            read_text(&gb, ImportFormat::MobaxtermIni, FileChoice::Gb18030),
            word
        );
        assert_ne!(read_text(&gb, ImportFormat::Csv, FileChoice::Utf8), word);
        assert_ne!(
            read_text(&gb, ImportFormat::SecureCrt, FileChoice::Auto),
            word
        );
        let profile = "full address:s:lab.example\r\nusername:s:测试用户\r\n";
        let raw: Vec<_> = profile.encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(read_text(&raw, ImportFormat::RdpFile, FileChoice::Auto), profile);
        for little in [true, false] {
            let mut bytes = if little {
                vec![255, 254]
            } else {
                vec![254, 255]
            };
            for u in word.encode_utf16() {
                bytes.extend(if little {
                    u.to_le_bytes()
                } else {
                    u.to_be_bytes()
                });
            }
            assert_eq!(
                read_text(&bytes, ImportFormat::RdpFile, FileChoice::Auto),
                word
            );
        }
        assert_eq!(
            read_text(b"\xef\xbb\xbfhello", ImportFormat::Csv, FileChoice::Auto),
            "hello"
        );
    }
}
