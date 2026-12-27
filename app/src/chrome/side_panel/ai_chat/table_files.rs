use super::*;
use netcatty_chat_ui::ai::TableExport;
use std::io::Write;


#[cfg(all(test, feature = "ui-tests"))]
#[derive(Default)]
pub(crate) struct IsolatedClipboard(pub Option<String>);
#[cfg(all(test, feature = "ui-tests"))]
impl Global for IsolatedClipboard {}

fn copy(text: String, html: String, cx: &mut App) -> Result<(), String> {
    #[cfg(all(test, feature = "ui-tests"))]
    if cx.has_global::<IsolatedClipboard>() {
        cx.global_mut::<IsolatedClipboard>().0 = Some(html);
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        return Ok(());
    }
    crate::chrome::clipboard::system(cx)
        .map_err(|e| e.to_string())?
        .set()
        .html(html, Some(text))
        .map_err(|e| e.to_string())
}
pub(super) fn export(data: TableExport, cx: &mut App) -> bool {
    match data {
        TableExport::Copy { text, html } => match copy(text, html, cx) {
            Ok(()) => true,
            Err(e) => {
                crate::chrome::overlays::toast_error(e, None);
                false
            }
        },
        TableExport::Download { filename, text } => {
            let dir = dirs::download_dir()
                .or_else(dirs::home_dir)
                .unwrap_or_else(|| ".".into());
            let picker = cx.prompt_for_new_path(&dir, Some(filename));
            let worker = cx.background_executor().clone();
            cx.spawn(async move |cx: &mut AsyncApp| {
                let result = match picker.await {
                    Ok(Ok(Some(path))) => {
                        worker
                            .spawn(async move {
                                let parent = path
                                    .parent()
                                    .ok_or_else(|| "Missing destination directory.".to_owned())?;
                                let mut temp = tempfile::NamedTempFile::new_in(parent)
                                    .map_err(|e| e.to_string())?;
                                temp.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
                                temp.persist(path).map_err(|e| e.to_string())?;
                                Ok(())
                            })
                            .await
                    }
                    Ok(Ok(None)) => return,
                    Ok(Err(e)) => Err(e.to_string()),
                    Err(e) => Err(e.to_string()),
                };
                if let Err(e) = result {
                    cx.update(|_| {
                        crate::chrome::overlays::toast_error(e, None);
                    });
                }
            })
            .detach();
            true
        }
    }
}
