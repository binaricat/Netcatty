//! Failed copies outlive panels, but never enter another chat's send context.
use super::{AiPanelRuntimeGlobal, App, Arc, Mutex, Window};
use crate::chrome::overlays::{toast_error, toast_success};
use gpui_kit::{PromptButton, PromptLevel};
use serde_json::Value;
use std::{collections::VecDeque, io, path::Path};

pub(crate) type Queue = Arc<Mutex<VecDeque<Arc<Value>>>>;

pub(crate) fn pending(dir: Option<&Path>, cx: &App) -> Option<Queue> {
    let queue = cx
        .try_global::<AiPanelRuntimeGlobal>()?
        .recovery
        .get(dir?)?;
    (!queue.lock().is_empty()).then(|| queue.clone())
}

fn save(path: &Path, record: &Value) -> io::Result<()> {
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    serde_json::to_writer(&mut file, &[record])?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path)?;
    Ok(())
}

pub(crate) fn prompt(queue: Queue, window: &mut Window, cx: &mut App) {
    let Some(record) = queue.lock().front().cloned() else {
        return;
    };
    let title = record["title"].as_str().unwrap_or("Chat");
    let answer = window.prompt(
        PromptLevel::Warning,
        "Catty backup failed",
        Some(&format!("{title} is only in memory. Save the chat and attachments as plain JSON in a private location, or discard this copy.")),
        &[PromptButton::cancel("Cancel"), PromptButton::ok("Save a copy…"), PromptButton::new("Discard copy")],
        cx,
    );
    cx.spawn(async move |cx| {
        match answer.await {
            Ok(1) => {
                let dir = dirs::home_dir().unwrap_or_else(|| ".".into());
                let picker =
                    cx.update(|cx| cx.prompt_for_new_path(&dir, Some("chat-conflict.json")));
                let path = match picker.await {
                    Ok(Ok(Some(path))) => path,
                    Ok(Ok(None)) => return,
                    _ => {
                        toast_error("Cannot open file chooser. Copy still in memory.", None);
                        return;
                    }
                };
                let copy = record.clone();
                if let Err(error) = cx
                    .background_executor()
                    .spawn(async move { save(&path, &copy) })
                    .await
                {
                    toast_error(
                        format!("Copy still in memory. Choose a new file: {error}"),
                        None,
                    );
                    return;
                }
                toast_success("Saved a copy. Use History → Import to recover it.", None);
            }
            Ok(2) => {}
            _ => return,
        }
        queue.lock().retain(|item| !Arc::ptr_eq(item, &record));
        cx.update(|cx| cx.refresh_windows());
    })
    .detach();
}

#[test]
fn recovery_export_never_replaces_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("chat.json");
    let record = serde_json::json!({"id":"new","messages":[{"content":"late"}]});
    save(&path, &record).unwrap();
    assert_eq!(
        save(&path, &Value::Null).unwrap_err().kind(),
        io::ErrorKind::AlreadyExists
    );
    assert_eq!(
        serde_json::from_slice::<Vec<Value>>(&std::fs::read(path).unwrap()).unwrap(),
        [record]
    );
}
