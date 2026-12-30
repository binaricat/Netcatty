use ashpd::{
    Error, WindowIdentifier,
    desktop::{
        ResponseError,
        file_chooser::{FileFilter, SaveFileRequest},
    },
};
use std::{os::raw::c_ulong, path::PathBuf};

pub(super) async fn choose(
    parent: c_ulong,
    directory: PathBuf,
    filename: String,
) -> Result<Option<PathBuf>, String> {
    let filters = [
        ("Text Files", "*.txt"),
        ("Log Files", "*.log"),
        ("HTML Files", "*.html"),
        ("All Files", "*"),
    ]
    .map(|(label, pattern)| FileFilter::new(label).glob(pattern));
    let request = SaveFileRequest::default()
        .identifier(WindowIdentifier::from_xid(parent))
        .title("Save File")
        .modal(true)
        .current_folder(directory)
        .map_err(|e| e.to_string())?
        .current_name(filename.as_str())
        .current_filter(filters[0].clone())
        .filters(filters)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    let selection = match request.response() {
        Ok(selection) => selection,
        Err(Error::Response(ResponseError::Cancelled)) => return Ok(None),
        Err(e) => return Err(e.to_string()),
    };
    let uri = selection
        .uris()
        .first()
        .ok_or("The save dialog returned no file.")?;
    let path = url::Url::parse(uri.as_str())
        .map_err(|error| error.to_string())?
        .to_file_path()
        .map_err(|_| "The save dialog returned a non-local file.")?;
    Ok(Some(path))
}
