use super::*;
use crate::chrome::vault::notes::NotesAction;
use netcatty_domain::models::{
    VaultNoteMarkdownExportFile, VaultNotesExportScope, build_vault_note_markdown_export_files,
    sanitize_note_export_file_name_part,
};
use netcatty_ui::i18n::Messages;
use std::io::Write;
use std::path::Path;

enum NoteDownload {
    Markdown(VaultNoteMarkdownExportFile),
    Zip {
        name: String,
        files: Vec<VaultNoteMarkdownExportFile>,
    },
}

impl NoteDownload {
    fn name(&self) -> &str {
        match self {
            Self::Markdown(file) => &file.name,
            Self::Zip { name, .. } => name,
        }
    }

    fn write(&self, destination: &Path) -> std::io::Result<()> {
        let parent = destination.parent().unwrap_or_else(|| Path::new("."));
        let mut stage = tempfile::NamedTempFile::new_in(parent)?;
        match self {
            Self::Markdown(file) => stage.write_all(file.content.as_bytes())?,
            Self::Zip { files, .. } => {
                let mut archive = zip::ZipWriter::new(stage.as_file_mut());
                let options = zip::write::SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored);
                for file in files {
                    archive.start_file(&file.name, options)?;
                    archive.write_all(file.content.as_bytes())?;
                }
                archive.finish()?;
            }
        }
        stage.persist(destination)?;
        Ok(())
    }
}

impl NetcattyShell {
    pub(super) fn download_notes(&mut self, action: &NotesAction, cx: &mut Context<Self>) {
        let messages = Messages::current(cx);
        let page = &mut self.vault_subpages.notes;
        page.export_menu_open = false;
        page.row_menu_note_id = None;
        page.group_menu = None;
        let download = match action {
            NotesAction::ExportSingleNote(id) => {
                let Some(note) = page.notes.iter().find(|n| n.id == *id) else {
                    return;
                };
                let title = sanitize_note_export_file_name_part(Some(&note.title), "note");
                NoteDownload::Markdown(VaultNoteMarkdownExportFile {
                    name: format!("{title}.md"),
                    content: note.markdown.clone(),
                })
            }
            NotesAction::ExportNotes | NotesAction::ExportGroup(_) => {
                let (scope, name) = match action {
                    NotesAction::ExportGroup(path) => (
                        VaultNotesExportScope::Group(path.clone()),
                        sanitize_note_export_file_name_part(Some(path), "notes"),
                    ),
                    _ => (VaultNotesExportScope::All, "all".into()),
                };
                let Some(vault) = &self.vault_runtime else {
                    return;
                };
                let mut notes = vault.payload().notes.clone();
                let drafts = &self.side_panel_state.notes.drafts;
                for note in &mut notes {
                    if let Some((_, content)) = drafts.get(&note.id) {
                        note.content.clone_from(content);
                    }
                }
                let files = build_vault_note_markdown_export_files(
                    &notes,
                    &scope,
                    chrono::Utc::now().timestamp_millis(),
                );
                if files.is_empty() {
                    crate::chrome::overlays::toast_warning(
                        messages.text("notes.export.toast.empty"),
                        None,
                    );
                    return;
                }
                NoteDownload::Zip {
                    name: format!("netcatty-notes-{name}.zip"),
                    files,
                }
            }
            _ => return,
        };
        let count = match &download {
            NoteDownload::Markdown(_) => 1,
            NoteDownload::Zip { files, .. } => files.len(),
        };
        let success = messages.format(
            "notes.export.toast.success",
            &[("count", &count.to_string())],
        );
        let dir = dirs::download_dir()
            .or_else(dirs::home_dir)
            .unwrap_or_default();
        let picker = cx.prompt_for_new_path(&dir, Some(download.name()));
        cx.spawn(async move |_, cx| {
            let path = match picker.await {
                Ok(Ok(Some(path))) => path,
                Ok(Err(_)) => {
                    cx.update(|_| toast_error(messages.text("notes.export.toast.failed"), None));
                    return;
                }
                _ => return,
            };
            let result = cx
                .background_executor()
                .spawn(async move { download.write(&path) })
                .await;
            cx.update(|cx| {
                match result {
                    Ok(()) => toast_success(success, None),
                    Err(_) => toast_error(messages.text("notes.export.toast.failed"), None),
                };
                cx.refresh_windows();
            });
        })
        .detach();
    }
}
